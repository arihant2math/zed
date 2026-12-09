//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/ToggleFeatureIntention.kt

use rover_base::bundle::RsBundle;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::lang_core::RsPsiPattern;
use rover_core::macros::RsExpandedElementSyntaxTokenExt;
use rover_core::psi::attr_cache::AttrCache;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{RsElementExt, RsLitExprExt, RsMetaItemRsMetaItemPsiOrStubExt};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsLitExpr, RsMetaItem};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rustc_hash::FxHashSet;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Enables or disables the Cargo feature named in `#[cfg(feature = "...")]` at the caret.
#[derive(Debug, Clone, Copy, Default)]
pub struct ToggleFeatureIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ToggleFeatureIntentionContext {
    pub feature_name: String,
    pub element: PsiNode<RsLitExpr>,
    /// The text of the intention, which says whether the feature gets enabled or disabled.
    pub text: String,
}

impl RsElementBaseIntentionAction for ToggleFeatureIntention {
    type Ctx = ToggleFeatureIntentionContext;

    fn text(&self) -> String {
        String::new()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.Rust.ToggleFeatureIntention.family.name", &[])
    }

    fn text_for(&self, ctx: &ToggleFeatureIntentionContext) -> String {
        ctx.text.clone()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn function_like_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<ToggleFeatureIntentionContext> {
        let expanded_elements = element
            .find_expansion_elements(db, &AttrCache::NoCache)
            .unwrap_or_else(|| vec![element.clone()]);
        let any_cfg_condition = RsPsiPattern::any_cfg_condition();
        let feature_meta_item = expanded_elements
            .iter()
            .filter_map(|token| token.parent_ancestors().find_map(RsMetaItem::cast))
            .map(PsiNode::new)
            .find(|meta| {
                meta.name(db).as_deref() == Some("feature")
                    && meta
                        .syntax(db)
                        .ancestors()
                        .any(|ancestor| any_cfg_condition.accepts(&SyntaxElement::Node(ancestor)))
            })?;

        let lit_expr = feature_meta_item.lit_expr(db)?;
        let feature_name = lit_expr.string_value(db)?;
        let is_enabled = Self::is_cargo_feature_enabled(
            db,
            &AnyRsElement::from_psi_node(lit_expr.psi())?,
            &feature_name,
        )?;

        let text = if is_enabled {
            RsBundle::message(
                "intention.Rust.ToggleFeatureIntention.disable",
                &[&feature_name],
            )
        } else {
            RsBundle::message(
                "intention.Rust.ToggleFeatureIntention.enable",
                &[&feature_name],
            )
        };

        Some(ToggleFeatureIntentionContext {
            feature_name,
            element: lit_expr,
            text,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: ToggleFeatureIntentionContext) {
        let db = ctx.db;
        let element = &applicable.element;
        let Some(cargo_project) = element.cargo_project(db) else {
            return;
        };
        let Some(pkg) = element.containing_cargo_package(db) else {
            return;
        };

        let Some(feature) = pkg
            .features()
            .find(|feature| feature.name == applicable.feature_name)
        else {
            return;
        };
        let Some(state) = pkg.feature_state().get(&applicable.feature_name).copied() else {
            return;
        };
        if let Some(cargo_projects) = db.cargo_projects() {
            cargo_projects.modify_features(
                &cargo_project,
                &FxHashSet::from_iter([feature]),
                !state,
            );
        }
    }
}

impl ToggleFeatureIntention {
    /// Whether the feature `name` of the workspace package of `element` is enabled; `None` if
    /// the package is not a workspace member or has no such feature.
    fn is_cargo_feature_enabled(db: &RoverDb, element: &AnyRsElement, name: &str) -> Option<bool> {
        let pkg = element.containing_cargo_package(db)?;
        if pkg.origin() != PackageOrigin::Workspace {
            return None;
        }

        let state = pkg.feature_state().get(name)?;
        Some(state.is_enabled())
    }
}
