//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsSortImplTraitMembersInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::Testmark;
use rover_base::text::TextRange;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsAbstractable, PsiElementExt, RsNamedElement, RsTraitOrImplExt, RsTraitRefExt,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsImplItem, RsVis};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects trait impls whose members are ordered differently from the members of the trait.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsSortImplTraitMembersInspection;

impl RsLocalInspectionTool for RsSortImplTraitMembersInspection {
    fn short_name(&self) -> &'static str {
        "RsSortImplTraitMembers"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.sort.impl.trait.members.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor { holder }.visit(db, element);
    }
}

pub struct RsSortImplTraitMembersInspectionTestmarks;

impl RsSortImplTraitMembersInspectionTestmarks {
    pub const IMPL_MEMBER_NOT_IN_TRAIT: Testmark = Testmark::new("ImplMemberNotInTrait");
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(impl_) = element
            .as_node()
            .and_then(|node| RsImplItem::cast(node.clone()))
            .map(PsiNode::new)
        else {
            return;
        };
        let Some(trait_) = impl_
            .trait_ref(db)
            .and_then(|trait_ref| trait_ref.resolve_to_trait(db))
        else {
            return;
        };
        let Some(type_ref) = impl_.type_reference(db) else {
            return;
        };
        if sorted_impl_items(
            db,
            &impl_.explicit_members(db),
            &trait_.explicit_members(db),
        )
        .is_none()
        {
            return;
        }
        let Some(first) = leading_range(&impl_.syntax_node(db)) else {
            return;
        };
        let impl_start = impl_.text_range().start();
        let text_range = TextRange::new(
            first.start() - impl_start,
            type_ref.text_range().end() - impl_start,
        );
        self.holder.register_problem_with_range_in_element(
            db,
            &impl_,
            text_range,
            RsBundle::message(
                "inspection.message.different.impl.member.order.from.trait",
                &[],
            ),
            vec![Box::new(SortImplTraitMembersFix {
                element: impl_.clone(),
            })],
            false,
        );
    }
}

/// The range of the first of the visibility, `default`, `unsafe` and `impl` of the impl.
fn leading_range(impl_: &RsImplItem) -> Option<TextRange> {
    let vis = impl_
        .syntax()
        .children()
        .find_map(RsVis::cast)
        .map(|vis| vis.syntax().text_range());
    let default = || {
        impl_
            .syntax()
            .children_with_tokens()
            .filter_map(|child| child.into_token())
            .find(|token| token.kind() == SyntaxKind::DEFAULT.raw())
            .map(|token| token.text_range())
    };
    let token_range = |token: Option<SyntaxToken>| token.map(|token| token.text_range());
    vis.or_else(default)
        .or_else(|| token_range(impl_.unsafe_()))
        .or_else(|| token_range(impl_.impl_()))
}

/// `impl_items` in the order of the corresponding `trait_items`; `None` if they are already in
/// that order or some impl item is not in the trait.
fn sorted_impl_items(
    db: &RoverDb,
    impl_items: &[AnyRsAbstractable],
    trait_items: &[AnyRsAbstractable],
) -> Option<Vec<AnyRsAbstractable>> {
    let trait_item_map: FxHashMap<_, _> = trait_items
        .iter()
        .enumerate()
        .map(|(index, item)| (key(db, item), index))
        .collect();
    let mut indexed = Vec::with_capacity(impl_items.len());
    for item in impl_items {
        let Some(&index) = trait_item_map.get(&key(db, item)) else {
            RsSortImplTraitMembersInspectionTestmarks::IMPL_MEMBER_NOT_IN_TRAIT.hit();
            return None;
        };
        indexed.push((index, item));
    }
    indexed.sort_by_key(|&(index, _)| index);
    let sorted: Vec<_> = indexed.into_iter().map(|(_, item)| item.clone()).collect();
    (sorted != impl_items).then_some(sorted)
}

/// The name and the kind identifying a member of a trait or an impl.
fn key(db: &RoverDb, member: &AnyRsAbstractable) -> (Option<SmolStr>, SyntaxKind) {
    (member.name(db), member.element_type())
}

/// Reorders the members of the impl as in the trait.
struct SortImplTraitMembersFix {
    element: PsiNode<RsImplItem>,
}

impl RsQuickFixBase for SortImplTraitMembersFix {
    type Element = PsiNode<RsImplItem>;

    fn element(&self) -> &PsiNode<RsImplItem> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.apply.same.member.order", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsImplItem>) {
        let db = ctx.db;
        let Some(trait_) = element
            .trait_ref(db)
            .and_then(|trait_ref| trait_ref.resolve_to_trait(db))
        else {
            return;
        };
        let impl_items = element.explicit_members(db);
        let trait_items = trait_.explicit_members(db);

        // As we're applying the fix, this will be non-null.
        let Some(sorted_impl_items) = sorted_impl_items(db, &impl_items, &trait_items) else {
            return;
        };
        let Some(root) = element.try_syntax(db) else {
            return;
        };
        let mut editor = SyntaxEditor::new(root);
        for (impl_item, expected) in impl_items.iter().zip(&sorted_impl_items) {
            if key(db, impl_item) != key(db, expected) {
                editor.replace(impl_item.syntax(db), expected.syntax(db));
            }
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot sort the impl members: {error}");
        }
    }
}
