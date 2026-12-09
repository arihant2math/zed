//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsStubElementTypes.kt

use rover_syntax::generated::SyntaxKind;

/// The stubbed element types that are looked up among the child stubs of other stubs.
pub struct RsStubElementTypes;

impl RsStubElementTypes {
    pub const INCLUDE_MACRO_ARGUMENT: SyntaxKind = SyntaxKind::INCLUDE_MACRO_ARGUMENT;
    pub const USE_GROUP: SyntaxKind = SyntaxKind::USE_GROUP;
    pub const ENUM_BODY: SyntaxKind = SyntaxKind::ENUM_BODY;
    pub const BLOCK_FIELDS: SyntaxKind = SyntaxKind::BLOCK_FIELDS;
    pub const VIS_RESTRICTION: SyntaxKind = SyntaxKind::VIS_RESTRICTION;
}
