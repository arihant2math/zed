//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/type/RsChainMethodTypeHintsProvider.kt

use std::cell::OnceCell;

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::crate_::CrateRef;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_file::RsFile;
use rover_core::resolve::ImplLookup;
use rover_core::types::BoundElement;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMethodCall, RsTraitItem};
use rover_syntax::red::SyntaxElement;

use crate::framework::{InlayHint, InlayHintKind, InlayHintPresentation};
use crate::hints::type_::RsTypeHintsPresentationFactory;

/// Which method chain hints [`RsChainMethodTypeHintsProvider`] shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsChainMethodTypeHintsProviderSettings {
    pub show_same_consecutive_types: bool,
    /// Show `impl Iterator<Item = …>` instead of the concrete type of an iterator.
    pub iterator_special_case: bool,
}

impl Default for RsChainMethodTypeHintsProviderSettings {
    fn default() -> RsChainMethodTypeHintsProviderSettings {
        RsChainMethodTypeHintsProviderSettings {
            show_same_consecutive_types: true,
            iterator_special_case: true,
        }
    }
}

/// Type hints at the end of the lines of a method call chain split over several lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsChainMethodTypeHintsProvider;

impl RsChainMethodTypeHintsProvider {
    pub const KEY: &'static str = "chain-method.hints";

    pub fn key(&self) -> &'static str {
        Self::KEY
    }

    pub fn name(&self) -> String {
        RsBundle::message("settings.rust.inlay.hints.title.method.chains", &[])
    }

    pub fn preview_text(&self) -> Option<&'static str> {
        None
    }

    pub fn kind(&self) -> InlayHintKind {
        InlayHintKind::Chaining
    }

    pub fn create_settings(&self) -> RsChainMethodTypeHintsProviderSettings {
        RsChainMethodTypeHintsProviderSettings::default()
    }

    pub fn get_collector_for<'db>(
        &self,
        db: &'db RoverDb,
        file: &RsFile,
        settings: RsChainMethodTypeHintsProviderSettings,
    ) -> RsChainMethodTypeHintsCollector<'db> {
        todo!()
    }

    /// Runs the collector over every element of `file` intersecting `range` (the whole file if
    /// `None`) and returns the collected hints.
    pub fn collect_hints(
        &self,
        db: &RoverDb,
        file: &RsFile,
        settings: RsChainMethodTypeHintsProviderSettings,
        range: Option<TextRange>,
    ) -> Vec<InlayHint> {
        todo!()
    }
}

/// Collects the method chain hints of one file, element by element.
pub struct RsChainMethodTypeHintsCollector<'db> {
    db: &'db RoverDb,
    file: RsFile,
    crate_: Option<CrateRef>,
    settings: RsChainMethodTypeHintsProviderSettings,
    type_hints_factory: RsTypeHintsPresentationFactory<'db>,
    /// The lookup and the `Iterator` trait of the file, computed on the first method chain.
    lookup_and_iterator_trait: OnceCell<(
        Option<ImplLookup<'db>>,
        Option<BoundElement<PsiNode<RsTraitItem>>>,
    )>,
    sink: Vec<InlayHint>,
}

impl<'db> RsChainMethodTypeHintsCollector<'db> {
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

    fn present_type_for_method_call(&mut self, call: &PsiNode<RsMethodCall>, type_: &Ty) {
        todo!()
    }

    /// Returns a fake `impl Iterator<Item = ...>` type if `type_` implements the `Iterator` trait
    /// and the `iterator_special_case` setting is enabled.
    fn normalize_type(
        &self,
        type_: &Ty,
        lookup: Option<&ImplLookup<'db>>,
        iterator_trait: Option<&BoundElement<PsiNode<RsTraitItem>>>,
    ) -> Ty {
        todo!()
    }
}

/// The context menu disabling the provider has no headless counterpart; the inset is the
/// `padding_left` of the hint.
fn with_disable_action(presentation: InlayHintPresentation) -> InlayHintPresentation {
    presentation
}

fn is_last_in_chain(db: &RoverDb, call: &PsiNode<RsMethodCall>) -> bool {
    todo!()
}

fn is_last_on_line_rs_method_call(db: &RoverDb, call: &PsiNode<RsMethodCall>) -> bool {
    todo!()
}

fn is_last_on_line_psi_element(db: &RoverDb, element: &SyntaxElement) -> bool {
    todo!()
}

fn method_call_type(db: &RoverDb, call: &PsiNode<RsMethodCall>) -> Ty {
    todo!()
}

fn collect_chain(db: &RoverDb, call: &PsiNode<RsMethodCall>) -> Vec<PsiNode<RsMethodCall>> {
    todo!()
}

fn collect_expanded_chain(
    db: &RoverDb,
    call: &PsiNode<RsMethodCall>,
) -> Option<Vec<PsiNode<RsMethodCall>>> {
    todo!()
}
