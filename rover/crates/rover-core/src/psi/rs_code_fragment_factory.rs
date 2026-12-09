//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsCodeFragmentFactory.kt

use rover_cargo::project::workspace::Target;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rustc_hash::FxHashSet;

use crate::psi::element::{AnyRsElement, AnyRsMod, PsiNode};
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::resolve::namespace::Namespace;

pub const TMP_MOD_NAME: &str = "__tmp__";

/// Creates paths parsed and resolved in the context of other elements.
pub struct RsCodeFragmentFactory<'db> {
    pub db: &'db RoverDb,
    psi_factory: RsPsiFactory,
}

impl<'db> RsCodeFragmentFactory<'db> {
    pub fn new(db: &'db RoverDb) -> RsCodeFragmentFactory<'db> {
        RsCodeFragmentFactory {
            db,
            psi_factory: RsPsiFactory::new(),
        }
    }

    /// A path relative to the crate root of `target`; `path_text` must not start with `::`.
    pub fn create_crate_relative_path(
        &self,
        path_text: &str,
        target: &Target,
    ) -> Option<PsiNode<RsPath>> {
        todo!()
    }

    /// Parses `path` in `mode` as a path that resolves to items of the namespaces `ns` in the
    /// context of `context`.
    pub fn create_path(
        &self,
        path: &str,
        context: &AnyRsElement,
        mode: PathParsingMode,
        ns: &FxHashSet<Namespace>,
    ) -> Option<PsiNode<RsPath>> {
        todo!()
    }

    /// Parses `importing_path_name` in a temporary module placed in `context` that imports
    /// everything from `context` and `use_path` (from the extern crate `crate_name` if any).
    pub fn create_path_in_tmp_mod(
        &self,
        importing_path_name: &str,
        context: &AnyRsMod,
        mode: PathParsingMode,
        ns: &FxHashSet<Namespace>,
        use_path: &str,
        crate_name: Option<&str>,
    ) -> Option<PsiNode<RsPath>> {
        todo!()
    }
}
