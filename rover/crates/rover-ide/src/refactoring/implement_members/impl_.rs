//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/implementMembers/impl.kt

use std::cell::Ref;

use rover_core::import::ImportCandidate;
use rover_core::presentation::ImportingPsiRenderer;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{AnyRsAbstractable, TraitImplementationInfo};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::BoundElement;
use rover_db::RoverDb;
use rover_db::edit::PsiTransaction;
use rover_syntax::generated::nodes::{RsImplItem, RsMembers, RsTraitItem, RsTraitRef};
use rover_syntax::red::{SyntaxNode, SyntaxToken};

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::framework::refactoring::TraitMemberChooserUi;

/// Lets the user choose the missing members of the trait implemented by `impl_` and inserts
/// them. Shows a hint in `editor` if there is nothing to implement.
pub fn generate_trait_members(
    db: &RoverDb,
    impl_: &PsiNode<RsImplItem>,
    editor: Option<&mut Editor>,
    ui: &mut (impl TraitMemberChooserUi + ?Sized),
    transaction: &mut PsiTransaction,
) {
    todo!()
}

/// Generates missing trait members in a non-interactive way.
pub fn generate_missing_trait_members(
    ctx: &mut ActionContext<'_>,
    impl_: &PsiNode<RsImplItem>,
    trait_ref: &PsiNode<RsTraitRef>,
) {
    todo!()
}

fn find_members_to_implement(
    db: &RoverDb,
    impl_: &PsiNode<RsImplItem>,
    trait_ref: Option<&PsiNode<RsTraitRef>>,
) -> Option<(TraitImplementationInfo, BoundElement<PsiNode<RsTraitItem>>)> {
    todo!()
}

fn insert_new_trait_members(
    db: &RoverDb,
    selected: &[AnyRsAbstractable],
    impl_: &PsiNode<RsImplItem>,
    trait_: &BoundElement<PsiNode<RsTraitItem>>,
    editor: Option<&mut Editor>,
    transaction: &mut PsiTransaction,
) {
    todo!()
}

/// Replaces `{ 1 }` to `1`.
fn simplify_const_exprs(db: &RoverDb, inserted_members: &[AnyRsAbstractable]) {
    todo!()
}

fn create_extra_whitespaces_around_function(
    db: &RoverDb,
    left: &SyntaxNode,
    right: &SyntaxNode,
) -> SyntaxToken {
    todo!()
}

pub struct MembersGenerator {
    factory: RsPsiFactory,
    trait_: BoundElement<PsiNode<RsTraitItem>>,
    renderer: ImportingPsiRenderer,
}

impl MembersGenerator {
    pub fn new(
        db: &RoverDb,
        factory: RsPsiFactory,
        impl_: &PsiNode<RsImplItem>,
        trait_: BoundElement<PsiNode<RsTraitItem>>,
    ) -> MembersGenerator {
        todo!()
    }

    pub fn items_to_import(&self) -> Ref<'_, [ImportCandidate]> {
        self.renderer.items_to_import()
    }

    pub fn create_trait_members(&self, db: &RoverDb, members: &[AnyRsAbstractable]) -> RsMembers {
        todo!()
    }

    pub fn render_abstractable(&self, db: &RoverDb, element: &AnyRsAbstractable) -> String {
        todo!()
    }
}
