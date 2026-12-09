//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsSortImplTraitMembersInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::Testmark;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsAbstractable;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsImplItem;
use rover_syntax::red::SyntaxElement;
use smol_str::SmolStr;

use crate::framework::action::{ActionContext, LocalQuickFix};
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
        todo!()
    }
}

/// `impl_items` in the order of the corresponding `trait_items`; `None` if they are already in
/// that order or some impl item is not in the trait.
fn sorted_impl_items(
    db: &RoverDb,
    impl_items: &[AnyRsAbstractable],
    trait_items: &[AnyRsAbstractable],
) -> Option<Vec<AnyRsAbstractable>> {
    todo!()
}

/// The name and the kind identifying a member of a trait or an impl.
fn key(db: &RoverDb, member: &AnyRsAbstractable) -> (Option<SmolStr>, SyntaxKind) {
    todo!()
}

/// Reorders the members of the impl as in the trait.
struct SortImplTraitMembersFix {
    element: PsiNode<RsImplItem>,
}

impl LocalQuickFix for SortImplTraitMembersFix {
    fn name(&self) -> String {
        RsBundle::message("intention.name.apply.same.member.order", &[])
    }

    fn family_name(&self) -> String {
        self.name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }

    fn supports_macros(&self) -> bool {
        true
    }
}
