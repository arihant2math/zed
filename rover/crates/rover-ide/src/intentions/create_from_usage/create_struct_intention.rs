//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/createFromUsage/CreateStructIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::{AnyRsMod, PsiElement, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::{
    PathResolveStatus, RsPathExt, RsReferenceElementBase, RsStructLiteralFieldExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::extensions::{ExtensionsRsExprExt, ExtensionsRsPatBindingExt};
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsInferType, RsStructItem, RsStructLiteral, RsStructLiteralField,
};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use super::utils::{Tracker, get_visibility, get_writable_path_mod, navigate_to};
use crate::framework::{ActionContext, Editor, RsElementBaseIntentionAction};
use crate::utils::PsiInsertionPlace;
use crate::utils::template::EditorExtExt;

#[derive(Debug, Clone, Copy, Default)]
pub struct CreateStructIntention;

pub struct CreateStructIntentionContext {
    pub name: SmolStr,
    pub struct_literal: PsiNode<RsStructLiteral>,
    pub target_mod: AnyRsMod,
    pub place: PsiInsertionPlace,
}

impl RsElementBaseIntentionAction for CreateStructIntention {
    type Ctx = CreateStructIntentionContext;

    fn text(&self) -> String {
        self.family_name()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.create.struct", &[])
    }

    fn text_for(&self, ctx: &CreateStructIntentionContext) -> String {
        RsBundle::message("intention.name.create.struct", &[&ctx.name.as_str()])
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<CreateStructIntentionContext> {
        let parent = PsiNode::new(RsNode::from(element.parent()?));
        let path = parent.context_or_self::<PsiNode<rover_syntax::generated::nodes::RsPath>>(db)?;
        let struct_literal = path.context_strict::<PsiNode<RsStructLiteral>>(db)?;
        if struct_literal.path(db).as_ref() != Some(&path) {
            return None;
        }
        if path.resolve_status(db) != PathResolveStatus::Unresolved {
            return None;
        }

        let target_mod = get_writable_path_mod(db, &path)?;
        let name = RsReferenceElementBase::reference_name(&path, db)?;
        let place = PsiInsertionPlace::for_item_in_mod_before(db, &target_mod, &struct_literal)?;

        Some(CreateStructIntentionContext {
            name,
            struct_literal,
            target_mod,
            place,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: CreateStructIntentionContext) {
        let db = ctx.db;
        let Some(new_struct) = Self::build_struct(db, &applicable) else {
            return;
        };
        let types: Vec<Ty> = literal_fields(db, &applicable.struct_literal)
            .iter()
            .filter_map(|field| Some(PsiNode::new(field.syntax_node(db).expr()?).type_(db)))
            .collect();

        let mut editor = SyntaxEditor::new(applicable.place.root());
        applicable
            .place
            .insert(&mut editor, new_struct.syntax_node(db).syntax().clone());

        let mut tracker = Tracker::default();
        let literal_file_id = applicable.struct_literal.syntax(db).file_id();
        let literal = literal_file_id
            .map(|file_id| tracker.track(file_id, applicable.struct_literal.text_range()));
        let Some(inserted) = tracker.insert(ctx, editor) else {
            return;
        };
        tracker.separate_by_lines(ctx, inserted);
        tracker.format(ctx, inserted);
        tracker.import_types::<RsStructItem>(ctx, inserted, &types);

        let Some(inserted_struct) = tracker.get(inserted).node::<RsStructItem>(db) else {
            return;
        };
        let fields = inserted_struct
            .block_fields(db)
            .map(|it| it.named_field_decl_list(db))
            .unwrap_or_default();
        let can_run_template = ctx
            .editor
            .as_deref()
            .is_some_and(|editor| editor.can_run_template_for(db, &inserted_struct));
        if can_run_template && !fields.is_empty() {
            let Some(editor) = ctx.editor.as_deref_mut() else {
                return;
            };
            let unknown_types = inserted_struct.descendants_of_type::<PsiNode<RsInferType>>(db);
            let Some(mut template) = editor.new_template_builder(db, &inserted_struct) else {
                return;
            };

            // Replace unknown types
            for unknown_type in &unknown_types {
                template.replace_element(db, unknown_type, None);
            }

            // Replace field names
            let literal_fields = literal
                .and_then(|it| tracker.get(it).node::<RsStructLiteral>(db))
                .map(|it| literal_fields(db, &it))
                .unwrap_or_default();
            for field in &fields {
                let Some(identifier) = field.syntax_node(db).identifier() else {
                    continue;
                };
                let Some(element) = TokenElement::new(&identifier) else {
                    continue;
                };
                let variable = template.introduce_variable(db, &element, None);
                let literal_identifier = literal_fields
                    .iter()
                    .filter_map(|it| it.syntax_node(db).identifier())
                    .find(|it| it.text() == identifier.text());
                let Some(literal_element) = literal_identifier.as_ref().and_then(TokenElement::new)
                else {
                    continue;
                };
                variable.replace_element_with_variable(db, &mut template, &literal_element);
            }
            template.run_inline(db);
        } else {
            let offset = inserted_struct
                .syntax_node(db)
                .identifier()
                .map_or(tracker.get(inserted).range.start(), |it| {
                    it.text_range().start()
                });
            navigate_to(ctx, tracker.get(inserted), offset);
        }
    }
}

impl CreateStructIntention {
    fn build_struct(
        db: &RoverDb,
        ctx: &CreateStructIntentionContext,
    ) -> Option<PsiNode<RsStructItem>> {
        let factory = RsPsiFactory::new();
        let source = ctx.struct_literal.containing_mod(db)?;
        let visibility = get_visibility(db, &ctx.target_mod, &source);
        let fields = Self::generate_fields(db, &ctx.struct_literal, visibility);
        factory
            .try_create_struct(&format!("{visibility}struct {}{fields}", ctx.name))
            .map(PsiNode::new)
    }

    pub fn generate_fields(
        db: &RoverDb,
        struct_literal: &PsiNode<RsStructLiteral>,
        visibility: &str,
    ) -> String {
        let fields_joined = literal_fields(db, struct_literal)
            .iter()
            .map(|field| {
                let name = RsReferenceElementBase::reference_name(field, db).unwrap_or_default();
                let ty = match field.syntax_node(db).expr() {
                    Some(expr) => PsiNode::new(expr).type_(db),
                    None => field
                        .resolve_to_binding(db)
                        .map(|binding| binding.type_(db))
                        .unwrap_or_else(Ty::unknown),
                };
                let ty = ty.render_insertion_safe(
                    db,
                    None,
                    usize::MAX,
                    &FxHashSet::default(),
                    true,
                    true,
                    true,
                    true,
                );
                format!("{visibility}{name}: {ty}")
            })
            .collect::<Vec<_>>()
            .join(",\n");
        format!(" {{\n{fields_joined}\n}}")
    }
}

fn literal_fields(
    db: &RoverDb,
    struct_literal: &PsiNode<RsStructLiteral>,
) -> Vec<PsiNode<RsStructLiteralField>> {
    struct_literal
        .syntax_node(db)
        .struct_literal_body()
        .map(|body| body.struct_literal_field_list().map(PsiNode::new).collect())
        .unwrap_or_default()
}

/// A token of a template, represented by the node containing it.
struct TokenElement {
    parent: PsiNode<RsNode>,
    range: TextRange,
}

impl TokenElement {
    fn new(token: &SyntaxToken) -> Option<TokenElement> {
        Some(TokenElement {
            parent: PsiNode::new(RsNode::from(token.parent()?)),
            range: token.text_range(),
        })
    }
}

impl PsiElement for TokenElement {
    fn psi(&self) -> PsiNode<RsNode> {
        self.parent.clone()
    }

    fn text_range(&self) -> TextRange {
        self.range
    }
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;
    use rover_syntax::generated::nodes::RsFunction;

    use super::*;

    fn insert_struct(text: &str, struct_text: &str) -> String {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let function = root.descendants().find_map(RsFunction::cast).unwrap();
        let new_struct = RsPsiFactory::new().create_struct(struct_text);
        let mut editor = SyntaxEditor::new(root);
        editor.insert_before(function.syntax().clone(), new_struct.syntax().clone());
        let mut ctx = ActionContext::new(&db);
        let mut tracker = Tracker::default();
        let literal = tracker.track(file_id, function.syntax().text_range());
        let inserted = tracker.insert(&mut ctx, editor).unwrap();
        tracker.separate_by_lines(&mut ctx, inserted).unwrap();
        tracker.format(&mut ctx, inserted).unwrap();
        assert!(tracker.get(inserted).node::<RsStructItem>(&db).is_some());
        assert!(tracker.get(literal).node::<RsFunction>(&db).is_some());
        db.file_text(file_id).unwrap().to_string()
    }

    #[test]
    fn inserts_struct_before_item() {
        assert_eq!(
            insert_struct("fn main() {}", "struct Foo {\na: i32,\nb: bool\n}"),
            "struct Foo {\n    a: i32,\n    b: bool\n}\n\nfn main() {}"
        );
        assert_eq!(
            insert_struct("use a;\n\nfn main() {}", "struct Foo {\n\n}"),
            "use a;\n\nstruct Foo {}\n\nfn main() {}"
        );
    }
}
