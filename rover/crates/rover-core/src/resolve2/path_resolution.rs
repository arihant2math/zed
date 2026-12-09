//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/PathResolution.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacro;
use smol_str::SmolStr;

use crate::crate_::CratePersistentId;
use crate::psi::element::PsiNode;
use crate::resolve2::crate_def_map::{CrateDefMap, MacroIndex, ModData, PerNs};
use crate::resolve2::def_collector::{DeclMacroDefInfo, MacroDefInfo};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResolveMode {
    Import,
    Other,
}

impl CrateDefMap {
    /// Returns `reached_fixed_point = true` if we are sure that additions to
    /// [`ModData::visible_items`] wouldn't change the result.
    pub fn resolve_path_fp(
        &self,
        containing_mod: &ModData,
        path: &[SmolStr],
        mode: ResolveMode,
        with_invisible_items: bool,
    ) -> ResolvePathResult {
        todo!()
    }

    pub fn resolve_macro_call_to_macro_def_info(
        &self,
        containing_mod: &ModData,
        macro_path: &[SmolStr],
        macro_index: &MacroIndex,
    ) -> Option<MacroDefInfo> {
        todo!()
    }

    fn resolve_name_in_extern_prelude(&self, name: &str) -> PerNs {
        todo!()
    }

    /// Only when resolving `name` in `extern crate name;`.
    pub fn resolve_extern_crate_as_def_map(&self, name: &str) -> Option<&CrateDefMap> {
        if name == "self" {
            Some(self)
        } else {
            self.direct_dependencies_def_maps.get(name).map(|it| &**it)
        }
    }

    /// Resolves in:
    /// - legacy scope of macro (needed e.g. for `use name_ as name;`)
    /// - current module / scope
    /// - extern prelude
    /// - std prelude
    pub fn resolve_name_in_module(
        &self,
        mod_data: &ModData,
        name: &str,
        with_legacy_macros: bool,
    ) -> PerNs {
        todo!()
    }

    fn do_resolve_name_in_module(
        &self,
        mod_data: &ModData,
        name: &str,
        with_legacy_macros: bool,
    ) -> PerNs {
        todo!()
    }

    fn resolve_name_in_crate_root_or_extern_prelude(&self, name: &str) -> PerNs {
        todo!()
    }

    fn resolve_name_in_prelude(&self, name: &str) -> PerNs {
        todo!()
    }
}

impl ModData {
    fn resolve_macro_call_to_legacy_macro_def_info(
        &self,
        name: &str,
        macro_index: &MacroIndex,
    ) -> Option<MacroDefInfo> {
        todo!()
    }

    /// We take the first macro, because this code is used for resolution inside an import:
    /// ```text
    /// macro_rules! name_ { ... }
    /// use name_ as name;
    /// ```
    ///
    /// Multiple macro definitions before the import cause a compiler error:
    /// ```text
    /// macro_rules! name_ { ... }
    /// macro_rules! name_ { ... }
    /// use name_ as name;
    /// // error[E0659]: `name_` is ambiguous
    /// ```
    fn get_first_legacy_macro(&self, name: &str) -> Option<PerNs> {
        todo!()
    }
}

pub trait PathResolutionMacroDefInfoListExt {
    fn get_last_before(&self, macro_index: &MacroIndex) -> Option<MacroDefInfo>;
}

impl PathResolutionMacroDefInfoListExt for [MacroDefInfo] {
    fn get_last_before(&self, macro_index: &MacroIndex) -> Option<MacroDefInfo> {
        todo!()
    }
}

/// Used when the macro path is qualified.
/// - It is either a macro from another crate, then it has the `macro_export` attribute (and
///   there can't be two `macro_export` macros with the same name in the same mod).
/// - Or it is a reexport of a legacy macro, then we peek the first one (see
///   `get_first_legacy_macro` for details).
pub trait PathResolutionDeclMacroDefInfoListExt {
    fn single_public_or_first(&self) -> Arc<DeclMacroDefInfo>;
}

impl PathResolutionDeclMacroDefInfoListExt for [Arc<DeclMacroDefInfo>] {
    fn single_public_or_first(&self) -> Arc<DeclMacroDefInfo> {
        let mut exported = self.iter().filter(|it| it.has_macro_export);
        match (exported.next(), exported.next()) {
            (Some(single), None) => single.clone(),
            _ => self[0].clone(),
        }
    }
}

pub trait PathResolutionRsMacroListExt {
    fn single_public_or_first(&self, db: &RoverDb) -> PsiNode<RsMacro>;
}

impl PathResolutionRsMacroListExt for [PsiNode<RsMacro>] {
    fn single_public_or_first(&self, db: &RoverDb) -> PsiNode<RsMacro> {
        todo!()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathKind {
    Plain,

    /// `self` is `Super(0)`.
    Super(usize),

    /// Starts with `crate`.
    Crate,

    /// Starts with `::`.
    Absolute,

    /// `$crate` from a macro expansion.
    DollarCrate(CratePersistentId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PathInfo {
    kind: PathKind,
    /// The number of segments represented by `kind`.
    segments_to_skip: usize,
}

/// Examples:
/// - for path               `foo::bar` returns `PathInfo(PathKind::Plain, 0)`
/// - for path        `super::foo::bar` returns `PathInfo(PathKind::Super(1), 1)`
/// - for path `super::super::foo::bar` returns `PathInfo(PathKind::Super(2), 2)`
fn get_path_kind(path: &[SmolStr]) -> PathInfo {
    todo!()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvePathResult {
    pub resolved_def: PerNs,
    pub reached_fixed_point: bool,
    pub visited_other_crate: bool,
}

impl ResolvePathResult {
    pub fn empty(reached_fixed_point: bool) -> ResolvePathResult {
        ResolvePathResult {
            resolved_def: PerNs::EMPTY,
            reached_fixed_point,
            visited_other_crate: false,
        }
    }
}
