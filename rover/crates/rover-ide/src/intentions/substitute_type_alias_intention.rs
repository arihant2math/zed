//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/SubstituteTypeAliasIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::import::RsImportHelper;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsReferenceElement;
use rover_core::resolve::ref_::RsPathReferenceImplExt;
use rover_core::types::{ExtensionsRsTypeReferenceExt, Substitution};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsPath, RsTypeAlias, RsTypeReference};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::refactoring::inline_type_alias::{
    fill_path_with_actual_type, try_get_type_alias_substitution_using_parent,
};
use crate::utils::PsiModificationUtil;
use crate::utils::import::ImportUtilsImportCandidateExt;

/// Replaces a path to a type alias with the aliased type, substituting its type arguments.
#[derive(Debug, Clone, Copy, Default)]
pub struct SubstituteTypeAliasIntention;

#[derive(Debug, Clone)]
pub struct SubstituteTypeAliasIntentionContext {
    pub path: PsiNode<RsPath>,
    pub type_alias: PsiNode<RsTypeAlias>,
    pub type_alias_reference: PsiNode<RsTypeReference>,
    pub substitution: Substitution,
}

impl RsElementBaseIntentionAction for SubstituteTypeAliasIntention {
    type Ctx = SubstituteTypeAliasIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.substitute.type.alias", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<SubstituteTypeAliasIntentionContext> {
        let path = PsiNode::new(element.parent_ancestors().find_map(RsPath::cast)?);
        let target =
            RsReferenceElement::reference(&path, db)?.advanced_resolve_type_alias_to_impl(db)?;
        let type_alias = target.element.cast::<PsiNode<RsTypeAlias>>()?;
        let type_reference = type_alias.type_reference(db)?;

        if !PsiModificationUtil::can_replace(db, &path.syntax(db).into()) {
            return None;
        }

        Some(SubstituteTypeAliasIntentionContext {
            path,
            type_alias,
            type_alias_reference: type_reference,
            substitution: target.subst,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: SubstituteTypeAliasIntentionContext) {
        let db = ctx.db;
        let SubstituteTypeAliasIntentionContext {
            path,
            type_alias,
            type_alias_reference,
            substitution,
        } = applicable;
        let substitution = try_get_type_alias_substitution_using_parent(db, &path, &type_alias)
            .unwrap_or(substitution);
        let mut editor = SyntaxEditor::new(path.syntax(db).root());
        if fill_path_with_actual_type(db, &mut editor, &path, &type_alias_reference, &substitution)
            .is_none()
        {
            return;
        }
        RsImportHelper::import_type_references_from_ty(
            db,
            &path,
            &type_alias_reference.raw_type(db),
            true,
            true,
            &mut |candidate| candidate.import(db, &mut editor, &path),
        );
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot substitute the type alias: {error}");
        }
    }
}
