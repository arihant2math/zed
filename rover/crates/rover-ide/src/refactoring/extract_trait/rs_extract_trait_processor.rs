//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractTrait/RsExtractTraitProcessor.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, AnyRsItemElement, PsiNode};
use rover_core::psi::ext::AnyRsTraitOrImpl;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsImplItem, RsTraitItem};
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::framework::refactoring::RefactoringContext;
use crate::utils::extract_utils::GenericConstraints;

/// This refactoring can be applied to either inherent impl or trait.
///
/// ## `impl Struct`
/// - Create `trait NewTrait` and `impl NewTrait for Struct`
/// - Move members from `impl Struct` to `impl NewTrait for Struct`
/// - Find references to moved members and add trait imports
///
/// `impl Struct { ... }`
/// ⇒
/// ```
/// trait NewTrait { ... }
/// impl NewTrait for Struct { ... }
/// ```
///
///
/// ## `trait Trait`
/// - Create `trait NewTrait`, add super `: NewTrait`
/// - For each `impl Trait for Struct`:
///     - Create `impl NewTrait for Struct`
///     - Move members from `impl Trait for Struct` to `impl NewTrait for Struct`
///     - Find references to moved members and add trait imports
///
/// ```
/// trait OldTrait { ... }
/// impl OldTrait for StructN { ... }
/// ```
/// ⇒
/// ```
/// trait NewTrait { ... }
/// impl NewTrait for StructN { ... }
/// ```
pub struct RsExtractTraitProcessor {
    trait_or_impl: AnyRsTraitOrImpl,
    trait_name: String,
    members: Vec<AnyRsItemElement>,
}

pub(crate) struct MemberUsage {
    pub(crate) reference: Box<dyn RsReference>,
}

pub(crate) struct ImplUsage {
    pub(crate) impl_: PsiNode<RsImplItem>,
}

pub(crate) enum ExtractTraitUsage {
    Member(MemberUsage),
    Impl(ImplUsage),
}

impl RsExtractTraitProcessor {
    pub fn new(
        trait_or_impl: AnyRsTraitOrImpl,
        trait_name: String,
        members: Vec<AnyRsItemElement>,
    ) -> RsExtractTraitProcessor {
        RsExtractTraitProcessor {
            trait_or_impl,
            trait_name,
            members,
        }
    }

    pub fn trait_or_impl(&self) -> &AnyRsTraitOrImpl {
        &self.trait_or_impl
    }

    pub fn trait_name(&self) -> &str {
        &self.trait_name
    }

    pub fn members(&self) -> &[AnyRsItemElement] {
        &self.members
    }

    pub fn command_name() -> String {
        RsBundle::message("command.name.extract.trait", &[])
    }

    /// The elements shown as the subject of the refactoring: the trait or impl and the usages.
    pub(crate) fn usage_view_elements(&self, usages: &[ExtractTraitUsage]) -> Vec<AnyRsElement> {
        todo!()
    }

    /// Finds the impls of the trait and the references to the members, then performs the
    /// refactoring, adding its edits to the transaction of `ctx`.
    pub fn run(&self, ctx: &mut RefactoringContext<'_>) {
        let usages = self.find_usages(ctx.db);
        self.perform_refactoring(ctx, &usages);
    }

    pub(crate) fn find_usages(&self, db: &RoverDb) -> Vec<ExtractTraitUsage> {
        todo!()
    }

    pub(crate) fn perform_refactoring(
        &self,
        ctx: &mut RefactoringContext<'_>,
        usages: &[ExtractTraitUsage],
    ) {
        todo!()
    }

    fn create_new_trait_constraints(&self, db: &RoverDb) -> GenericConstraints {
        todo!()
    }

    fn create_new_trait(
        &self,
        ctx: &mut RefactoringContext<'_>,
        constraints: &GenericConstraints,
    ) -> Option<PsiNode<RsTraitItem>> {
        todo!()
    }

    /// `impl_` is either an inherent impl or an impl of an existing derived trait.
    fn create_new_impl(
        &self,
        ctx: &mut RefactoringContext<'_>,
        impl_: &PsiNode<RsImplItem>,
        trait_constraints: &GenericConstraints,
    ) -> Option<PsiNode<RsImplItem>> {
        todo!()
    }

    fn get_trait_visibility(&self, db: &RoverDb) -> String {
        todo!()
    }

    fn extract_members_from_old_impl(
        &self,
        ctx: &mut RefactoringContext<'_>,
        impl_: &PsiNode<RsImplItem>,
    ) -> String {
        todo!()
    }

    fn copy_attributes(
        &self,
        ctx: &mut RefactoringContext<'_>,
        source: &AnyRsTraitOrImpl,
        target: &AnyRsTraitOrImpl,
    ) {
        todo!()
    }

    fn add_derived_bound(&self, ctx: &mut RefactoringContext<'_>, trait_: &PsiNode<RsTraitItem>) {
        todo!()
    }

    fn add_trait_imports(
        &self,
        ctx: &mut RefactoringContext<'_>,
        usages: &[ExtractTraitUsage],
        trait_: &PsiNode<RsTraitItem>,
    ) {
        todo!()
    }
}

fn get_members_with_names(
    db: &RoverDb,
    impl_: &PsiNode<RsImplItem>,
    names: &FxHashSet<SmolStr>,
) -> Vec<AnyRsItemElement> {
    todo!()
}

/// Turns `element`, a copy of a member of an impl or a trait, into a member declaration of a
/// trait: removes the visibility, the body of a function, the value of a constant and the type
/// of a type alias.
pub fn make_abstract(
    db: &RoverDb,
    element: &SyntaxNode,
    psi_factory: &RsPsiFactory,
    editor: &mut SyntaxEditor,
) {
    todo!()
}
