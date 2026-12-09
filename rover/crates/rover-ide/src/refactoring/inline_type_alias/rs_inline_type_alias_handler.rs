//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineTypeAlias/RsInlineTypeAliasHandler.kt

use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTypeAlias;

use crate::framework::refactoring::RefactoringContext;

pub struct RsInlineTypeAliasHandler;

impl RsInlineTypeAliasHandler {
    /// Whether `element` is a type alias that can be inlined: a named alias of a type,
    /// without bounds (`type Foo: X = ...;`), declared in a module or a block and not expanded
    /// from a macro.
    pub fn can_inline_element(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        todo!()
    }

    /// Inlines `type_alias`, asking the user for the inline mode of the dialog
    /// (`RsInlineTypeAliasDialog`) unless in unit test mode.
    pub fn inline_element(
        &self,
        ctx: &mut RefactoringContext<'_>,
        type_alias: &PsiNode<RsTypeAlias>,
    ) {
        todo!()
    }
}
