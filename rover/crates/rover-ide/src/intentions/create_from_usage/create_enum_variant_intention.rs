//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/createFromUsage/CreateEnumVariantIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{
    PathResolveStatus, PsiElementSyntaxElementExt, RsEnumItemExt, RsNamedElement, RsPathExt,
    RsReferenceElement, RsReferenceElementBase,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsEnumItem, RsEnumVariant, RsPath, RsPathExpr, RsStructLiteral,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use super::create_struct_intention::CreateStructIntention;
use super::create_tuple_struct_intention::CreateTupleStructIntention;
use super::utils::Tracker;
use crate::framework::{ActionContext, Editor, RsElementBaseIntentionAction};
use crate::utils::PsiInsertionPlace;

#[derive(Debug, Clone, Copy, Default)]
pub struct CreateEnumVariantIntention;

pub struct CreateEnumVariantIntentionContext {
    pub path: PsiNode<RsPath>,
    pub enum_: PsiNode<RsEnumItem>,
    pub name: SmolStr,
    pub place: PsiInsertionPlace,
    pub comma_place: Option<PsiInsertionPlace>,
}

impl RsElementBaseIntentionAction for CreateEnumVariantIntention {
    type Ctx = CreateEnumVariantIntentionContext;

    fn text(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.create.enum.variant", &[])
    }

    fn text_for(&self, ctx: &CreateEnumVariantIntentionContext) -> String {
        RsBundle::message("intention.name.create.enum.variant", &[&ctx.name.as_str()])
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<CreateEnumVariantIntentionContext> {
        let parent = PsiNode::new(RsNode::from(element.parent()?));
        let path = parent.cast::<RsPath>()?;
        if path.syntax_node(db).identifier().as_ref() != Some(element) {
            return None;
        }
        if path.context(db)?.cast::<RsPath>().is_some() {
            return None;
        }
        if path.resolve_status(db) != PathResolveStatus::Unresolved {
            return None;
        }
        let name = RsReferenceElementBase::reference_name(&path, db)?;
        if name.chars().next()?.is_lowercase() {
            return None;
        }

        let qualifier = path.qualifier(db)?;
        let enum_ = qualifier
            .reference(db)?
            .resolve(db)?
            .cast::<PsiNode<RsEnumItem>>()?;
        let variants = enum_.variants(db);
        if variants
            .iter()
            .any(|it| it.name(db).is_some_and(|it| it == name))
        {
            return None;
        }

        let last_variant = variants
            .last()
            .filter(|variant| !has_trailing_comma(db, variant));
        let comma_place = match last_variant {
            Some(last_variant) => Some(PsiInsertionPlace::after(
                db,
                &SyntaxElement::Node(last_variant.syntax_node(db).syntax().clone()),
            )?),
            None => None,
        };
        let rbrace = enum_.enum_body(db)?.syntax_node(db).rbrace()?;
        let place = PsiInsertionPlace::before(db, &SyntaxElement::Token(rbrace))?;

        Some(CreateEnumVariantIntentionContext {
            path,
            enum_,
            name,
            place,
            comma_place,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: CreateEnumVariantIntentionContext) {
        let db = ctx.db;
        let factory = RsPsiFactory::new();

        let fields = Self::generate_fields(db, &applicable.path);
        let variant = factory.create_enum_variant(&format!("{}{fields}", applicable.name));

        let mut editor = SyntaxEditor::new(applicable.place.root());
        if let Some(comma_place) = &applicable.comma_place {
            comma_place.insert(&mut editor, factory.create_comma());
        }
        applicable.place.insert_multiple(
            &mut editor,
            vec![
                variant.syntax().clone().into(),
                factory.create_comma().into(),
                factory.create_newline().into(),
            ],
        );

        let mut tracker = Tracker::default();
        if let Some(inserted) = tracker.insert(ctx, editor) {
            tracker.format(ctx, inserted);
        }
    }
}

impl CreateEnumVariantIntention {
    fn generate_fields(db: &RoverDb, path: &PsiNode<RsPath>) -> String {
        let context = path.context(db);
        if let Some(struct_literal) = context.as_ref().and_then(|it| it.cast::<RsStructLiteral>()) {
            return CreateStructIntention::generate_fields(db, &struct_literal, "")
                .replace('\n', " ");
        }
        if let Some(context) = &context
            && context.cast::<RsPathExpr>().is_some()
            && let Some(call) = context.context(db).and_then(|it| it.cast::<RsCallExpr>())
        {
            return CreateTupleStructIntention::generate_fields(db, &call, "");
        }
        String::new()
    }
}

fn has_trailing_comma(db: &RoverDb, variant: &PsiNode<RsEnumVariant>) -> bool {
    SyntaxElement::Node(variant.syntax_node(db).syntax().clone())
        .get_next_non_comment_sibling()
        .is_some_and(|it| it.kind() == SyntaxKind::COMMA.raw())
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;

    fn insert_variant(text: &str, name: &str) -> String {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let enum_ = root
            .descendants()
            .find_map(RsEnumItem::cast)
            .map(PsiNode::new)
            .unwrap();
        let factory = RsPsiFactory::new();
        let mut editor = SyntaxEditor::new(root);
        let variants = enum_.variants(&db);
        if let Some(last) = variants
            .last()
            .filter(|variant| !has_trailing_comma(&db, variant))
        {
            editor.insert_after(
                last.syntax_node(&db).syntax().clone(),
                factory.create_comma(),
            );
        }
        let rbrace = enum_
            .enum_body(&db)
            .unwrap()
            .syntax_node(&db)
            .rbrace()
            .unwrap();
        editor.insert_all_before(
            rbrace,
            vec![
                factory.create_enum_variant(name).syntax().clone().into(),
                factory.create_comma().into(),
                factory.create_newline().into(),
            ],
        );
        let mut ctx = ActionContext::new(&db);
        let mut tracker = Tracker::default();
        let inserted = tracker.insert(&mut ctx, editor).unwrap();
        tracker.format(&mut ctx, inserted).unwrap();
        db.file_text(file_id).unwrap().to_string()
    }

    #[test]
    fn inserts_variants() {
        let cases = [
            ("enum E {\n    A,\n}", "enum E {\n    A,\n    B,\n}"),
            ("enum E {\n    A\n}", "enum E {\n    A,\n    B,\n}"),
            ("enum E {}", "enum E {\n    B,\n}"),
        ];
        for (before, after) in cases {
            let tail = "\nfn f() { E::B; }";
            assert_eq!(
                insert_variant(&format!("{before}{tail}"), "B"),
                format!("{after}{tail}")
            );
        }
    }
}
