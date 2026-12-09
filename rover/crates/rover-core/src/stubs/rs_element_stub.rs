//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/stubs/RsElementStub.kt

use rover_syntax::ast_traits::AstNode;

/// The base of the stubs of Rust elements. The parent link, the element type and the child list
/// that IntelliJ keeps in `StubBase` are stored by the [`rover_db::stubs::StubTree`] arena, so
/// an implementor only names the syntax node type it stands for.
pub trait RsElementStub {
    type Psi: AstNode;
}
