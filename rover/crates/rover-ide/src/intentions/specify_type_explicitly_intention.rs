//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/SpecifyTypeExplicitlyIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::import::RsImportHelper;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{RsBindingModeKind, RsPatBindingExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ExtensionsRsPatExt;
use rover_core::types::consts::const_::ConstKind;
use rover_core::types::infer::FoldExt;
use rover_core::types::ty::{Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsLetDecl, RsPat};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;

use crate::fixes::add_remaining_arms_fix::apply_and_reformat;
use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiInsertionPlace;
use crate::utils::import::import_candidates;

/// Adds the inferred type to a `let` declaration without one.
#[derive(Debug, Clone, Copy, Default)]
pub struct SpecifyTypeExplicitlyIntention;

pub struct SpecifyTypeExplicitlyIntentionContext {
    pub type_: Ty,
    pub let_decl: PsiNode<RsLetDecl>,
    pub place: PsiInsertionPlace,
}

impl RsElementBaseIntentionAction for SpecifyTypeExplicitlyIntention {
    type Ctx = SpecifyTypeExplicitlyIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.specify.type.explicitly", &[])
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.name.specify.type.explicitly", &[])
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<SpecifyTypeExplicitlyIntentionContext> {
        let let_decl_syntax = element.parent_ancestors().find_map(RsLetDecl::cast)?;
        if let_decl_syntax.type_reference().is_some() {
            return None;
        }
        if let Some(initializer) = let_decl_syntax.expr()
            && i64::from(element.text_range().start().raw())
                >= i64::from(initializer.syntax().text_range().start().raw()) - 1
        {
            return None;
        }
        let pat = let_decl_syntax.pat()?;
        let pat_type = PsiNode::new(pat.clone()).type_(db);
        if pat_type.contains_ty_of_class(|ty| {
            matches!(
                ty.kind(),
                TyKind::Unknown | TyKind::Infer(_) | TyKind::Anon(_)
            )
        }) || pat_type.contains_const_of_class(|const_| {
            matches!(
                const_.kind(),
                ConstKind::Unknown | ConstKind::InferVar(_) | ConstKind::Unevaluated(_)
            )
        }) {
            return None;
        }

        // let ref x = 1; // `i32` should be inserted instead of `&i32`
        let type_ = match (&pat, pat_type.kind()) {
            (RsPat::PatIdent(pat_ident), TyKind::Reference(reference))
                if pat_ident.pat_binding().is_some_and(|binding| {
                    matches!(
                        PsiNode::new(binding).binding_kind(db),
                        RsBindingModeKind::BindByReference(_)
                    )
                }) =>
            {
                reference.referenced.clone()
            }
            _ => pat_type,
        };

        let place = PsiInsertionPlace::after(db, &SyntaxElement::Node(pat.syntax().clone()))?;

        Some(SpecifyTypeExplicitlyIntentionContext {
            type_,
            let_decl: PsiNode::new(let_decl_syntax),
            place,
        })
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: SpecifyTypeExplicitlyIntentionContext,
    ) {
        let db = ctx.db;
        let factory = RsPsiFactory::new();
        let let_decl = &applicable.let_decl;
        let Some(context) = AnyRsElement::from_psi_node(let_decl.psi()) else {
            return;
        };
        let info = RsImportHelper::get_type_references_info_from_tys(
            db,
            let_decl,
            std::slice::from_ref(&applicable.type_),
            true,
            true,
        );
        let to_qualify: FxHashSet<_> = info.to_qualify.into_iter().collect();

        let created_type = factory.create_type(&applicable.type_.render_insertion_safe(
            db,
            Some(&context),
            usize::MAX,
            &to_qualify,
            true,
            false,
            true,
            true,
        ));

        let mut editor = SyntaxEditor::new(applicable.place.root());
        applicable.place.insert_multiple(
            &mut editor,
            vec![
                factory.create_colon().into(),
                created_type.syntax().clone().into(),
            ],
        );
        let mut candidates = Vec::new();
        RsImportHelper::import_elements(db, let_decl, info.to_import, &mut |candidate| {
            candidates.push(candidate.clone())
        });
        import_candidates(db, &mut editor, &candidates, let_decl);
        if let Err(error) = apply_and_reformat(ctx, editor) {
            tracing::error!("cannot specify the type explicitly: {error}");
        }
    }
}
