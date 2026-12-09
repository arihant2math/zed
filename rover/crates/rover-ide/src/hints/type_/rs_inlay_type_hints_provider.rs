//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/type/RsInlayTypeHintsProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::crate_::CrateRef;
use rover_core::psi::element::{AnyRsElement, PsiNode, RsNode};
use rover_core::psi::rs_file::RsFile;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsLetDecl, RsMacroCall, RsPat, RsPatBinding};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::{InlayHint, InlayHintKind, InlayHintPresentation};
use crate::hints::type_::RsTypeHintsPresentationFactory;

/// Which type hints [`RsInlayTypeHintsProvider`] shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsInlayTypeHintsProviderSettings {
    pub show_for_variables: bool,
    pub show_for_lambdas: bool,
    pub show_for_iterators: bool,
    pub show_for_placeholders: bool,
    pub show_obvious_types: bool,
}

impl Default for RsInlayTypeHintsProviderSettings {
    fn default() -> RsInlayTypeHintsProviderSettings {
        RsInlayTypeHintsProviderSettings {
            show_for_variables: true,
            show_for_lambdas: true,
            show_for_iterators: true,
            show_for_placeholders: true,
            show_obvious_types: false,
        }
    }
}

/// Type hints for `let` bindings, match arms, closure parameters, `for` loop variables and
/// `_` placeholders in type annotations.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsInlayTypeHintsProvider;

impl RsInlayTypeHintsProvider {
    const KEY: &'static str = "rust.type.hints";

    pub const PREVIEW_TEXT: &'static str = concat!(
        "struct Foo<T1, T2, T3> { x: T1, y: T2, z: T3 }\n",
        "\n",
        "fn main() {\n",
        "    let foo = Foo { x: 1, y: \"abc\", z: true };\n",
        "}",
    );

    pub fn key(&self) -> &'static str {
        Self::KEY
    }

    pub fn name(&self) -> String {
        RsBundle::message("settings.rust.inlay.hints.title.types", &[])
    }

    pub fn preview_text(&self) -> Option<&'static str> {
        Some(Self::PREVIEW_TEXT)
    }

    pub fn kind(&self) -> InlayHintKind {
        InlayHintKind::Type
    }

    pub fn create_settings(&self) -> RsInlayTypeHintsProviderSettings {
        RsInlayTypeHintsProviderSettings::default()
    }

    pub fn get_collector_for<'db>(
        &self,
        db: &'db RoverDb,
        file: &RsFile,
        settings: RsInlayTypeHintsProviderSettings,
    ) -> RsInlayTypeHintsCollector<'db> {
        todo!()
    }

    /// Runs the collector over every element of `file` intersecting `range` (the whole file if
    /// `None`) and returns the collected hints.
    pub fn collect_hints(
        &self,
        db: &RoverDb,
        file: &RsFile,
        settings: RsInlayTypeHintsProviderSettings,
        range: Option<TextRange>,
    ) -> Vec<InlayHint> {
        todo!()
    }
}

/// Collects the type hints of one file, element by element.
pub struct RsInlayTypeHintsCollector<'db> {
    db: &'db RoverDb,
    file: RsFile,
    crate_: Option<CrateRef>,
    settings: RsInlayTypeHintsProviderSettings,
    type_hints_factory: RsTypeHintsPresentationFactory<'db>,
    sink: Vec<InlayHint>,
}

impl<'db> RsInlayTypeHintsCollector<'db> {
    /// Collects the hints of `element` (not of its children). Returns whether the traversal
    /// should continue.
    pub fn collect(&mut self, element: &PsiNode<RsNode>) -> bool {
        todo!()
    }

    /// The hints collected so far.
    pub fn hints(&self) -> &[InlayHint] {
        &self.sink
    }

    pub fn into_hints(self) -> Vec<InlayHint> {
        self.sink
    }

    fn process_macro_call(&mut self, call: &PsiNode<RsMacroCall>) {
        todo!()
    }

    fn present_variable(&mut self, element: &PsiNode<RsNode>, is_expanded: bool) {
        todo!()
    }

    fn present_type_placeholders(&mut self, declaration: &PsiNode<RsLetDecl>, is_expanded: bool) {
        todo!()
    }

    fn present_lambda(&mut self, element: &PsiNode<RsNode>, is_expanded: bool) {
        todo!()
    }

    fn present_iterator(&mut self, element: &PsiNode<RsNode>, is_expanded: bool) {
        todo!()
    }

    fn present_type_for_pat(
        &mut self,
        pat: &PsiNode<RsPat>,
        expr: Option<&PsiNode<RsExpr>>,
        is_expanded: bool,
    ) {
        todo!()
    }

    fn present_type_for_binding(&mut self, binding: &PsiNode<RsPatBinding>, is_expanded: bool) {
        todo!()
    }

    fn add_hint(&mut self, offset: TextSize, type_: &Ty) {
        let presentation = with_disable_action(self.type_hints_factory.type_hint(type_));
        self.sink.push(InlayHint {
            offset,
            kind: InlayHintKind::Type,
            presentation,
            padding_left: true,
            padding_right: false,
            relates_to_preceding_text: false,
        });
    }
}

/// The context menu disabling the provider has no headless counterpart; the inset is the
/// `padding_left` of the hint.
fn with_disable_action(presentation: InlayHintPresentation) -> InlayHintPresentation {
    presentation
}

/// Don't show hints in such cases:
///
/// `let a = MyEnum::A(42);`
/// `let b = MyStruct { x: 42 };`
fn is_obvious(db: &RoverDb, pat: &PsiNode<RsPat>, declaration: Option<&AnyRsElement>) -> bool {
    todo!()
}

/// For `anchor` expanded from a function-like macro call, finds the corresponding offset in
/// `original_file`, but only if the macro body has enough context for showing hints:
///
/// `foo1! { let x = 1; }` expanded to `let x = 1;` - show hints
/// `foo2!(x, 1)` expanded to `let x = 1;` - don't show hints
fn find_original_offset(
    db: &RoverDb,
    anchor: &SyntaxElement,
    original_file: &RsFile,
) -> Option<TextSize> {
    todo!()
}

pub trait RsInlayTypeHintsProviderExt: Sized {
    /// The element itself, or, if it is under an attribute procedural macro, its counterpart in
    /// the expansion, found through the expansion of its leaf `get_leaf`. `None` if the element
    /// is disabled by cfg or can't be mapped to the expansion.
    fn find_expanded_by_leaf(
        &self,
        db: &RoverDb,
        explicit_crate: Option<&CrateRef>,
        get_leaf: impl FnOnce(&Self) -> Option<SyntaxToken>,
    ) -> Option<Self>;
}

impl<N: AstNode> RsInlayTypeHintsProviderExt for PsiNode<N> {
    fn find_expanded_by_leaf(
        &self,
        db: &RoverDb,
        explicit_crate: Option<&CrateRef>,
        get_leaf: impl FnOnce(&Self) -> Option<SyntaxToken>,
    ) -> Option<Self> {
        todo!()
    }
}
