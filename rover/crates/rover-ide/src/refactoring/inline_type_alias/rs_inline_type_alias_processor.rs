//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineTypeAlias/RsInlineTypeAliasProcessor.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::ext::RsNamedElement;
use rover_core::resolve::ref_::RsReference;
use rover_core::types::substitution::Substitution;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPath, RsTypeAlias, RsTypeReference, RsUseSpeck};
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::refactoring::RefactoringContext;

/// See also `SubstituteTypeAliasIntention`.
pub struct RsInlineTypeAliasProcessor {
    type_alias: PsiNode<RsTypeAlias>,
    reference: Option<Box<dyn RsReference>>,
    inline_this_only: bool,
}

struct PathUsage {
    path: PsiNode<RsPath>,
    substitution: Substitution,
}

struct PartitionedUsages {
    path_usages: Vec<PathUsage>,
    use_specks: Vec<PsiNode<RsUseSpeck>>,
    has_other_usages: bool,
}

impl RsInlineTypeAliasProcessor {
    pub fn new(
        type_alias: PsiNode<RsTypeAlias>,
        reference: Option<Box<dyn RsReference>>,
        inline_this_only: bool,
    ) -> RsInlineTypeAliasProcessor {
        RsInlineTypeAliasProcessor {
            type_alias,
            reference,
            inline_this_only,
        }
    }

    pub fn type_alias(&self) -> &PsiNode<RsTypeAlias> {
        &self.type_alias
    }

    pub fn inline_this_only(&self) -> bool {
        self.inline_this_only
    }

    /// The elements referring to the type alias: the single reference the refactoring was
    /// invoked on if inlining only this, all the references otherwise.
    pub fn find_usages(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        todo!()
    }

    pub fn perform_refactoring(&self, ctx: &mut RefactoringContext<'_>, usages: &[AnyRsElement]) {
        todo!()
    }

    /// Finds the usages of the type alias and performs the refactoring without a preview.
    pub fn run(&self, ctx: &mut RefactoringContext<'_>) {
        let usages = self.find_usages(ctx.db);
        self.perform_refactoring(ctx, &usages);
    }

    fn partition_usages(&self, db: &RoverDb, usages: &[AnyRsElement]) -> PartitionedUsages {
        todo!()
    }

    /// Imports the items referenced by the type of the alias into the modules of `inlined`,
    /// the paths replaced by the type.
    fn add_needed_imports(&self, ctx: &mut RefactoringContext<'_>, inlined: &[PsiNode<RsPath>]) {
        todo!()
    }

    pub fn get_command_name(&self, db: &RoverDb) -> String {
        RsBundle::message(
            "command.name.inline.type.alias",
            &[&self.type_alias.name(db).unwrap_or_default().as_str()],
        )
    }

    pub fn get_refactoring_id(&self) -> &'static str {
        "refactoring.inline.type.alias"
    }
}

/// ```text
/// type Foo<T> = Vec<T>;
/// fn main() {
///     let v = Foo::new();
///             ~~~ has substitution `T => T`
///             ~~~~~~~~ has substitution `Self => Vec<i32>`
///     v.push(1);
/// }
/// ```
pub fn try_get_type_alias_substitution_using_parent(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    type_alias: &PsiNode<RsTypeAlias>,
) -> Option<Substitution> {
    todo!()
}

/// Records in `editor` the replacement of `path` by `type_reference` with `substitution`
/// applied. Returns the node replacing the path, or the parent of the path if it is replaced
/// as a whole.
///
/// ```text
/// type Foo<T> = Vec<T>;
///               ~~~~~~ type
/// fn main() {
///     let _: Foo<i32>;
///            ~~~~~~~~ path
/// }                   subst = "T => i32"
/// ```
pub fn fill_path_with_actual_type(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    path: &PsiNode<RsPath>,
    type_reference: &PsiNode<RsTypeReference>,
    substitution: &Substitution,
) -> Option<SyntaxNode> {
    todo!()
}

fn fill_path_with_actual_type_text(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    path: &PsiNode<RsPath>,
    type_text: &str,
) -> Option<SyntaxNode> {
    todo!()
}
