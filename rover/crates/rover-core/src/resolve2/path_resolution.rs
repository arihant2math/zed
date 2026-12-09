//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve2/PathResolution.kt

use std::sync::Arc;

use rover_cargo::project::workspace::Edition;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacro;
use smol_str::SmolStr;

use crate::crate_::CratePersistentId;
use crate::macros::decl::MACRO_DOLLAR_CRATE_IDENTIFIER;
use crate::psi::element::PsiNode;
use crate::psi::ext::rs_macro::RsMacroExt;
use crate::resolve2::crate_def_map::{
    CrateDefMap, MacroIndex, ModData, PerNs, RESOLVE_LOG, VisItem, Visibility,
};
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
        let PathInfo {
            kind: path_kind,
            segments_to_skip: mut first_segment_index,
        } = get_path_kind(path);
        // We use `PerNs` and not `ModData` for the first segment, because the path could be
        // one-segment: `use crate as foo;` and `use func as func2;`.
        let first_segment_per_ns = match path_kind {
            PathKind::DollarCrate(crate_id) => {
                let def_map = self.get_def_map(crate_id).unwrap_or_else(|| {
                    panic!("Can't find DefMap for path {}", path.join("::"))
                });
                def_map.root_as_per_ns.clone()
            }
            PathKind::Crate => self.root_as_per_ns.clone(),
            PathKind::Super(level) => {
                let Some(mod_data) = containing_mod.get_nth_parent(level) else {
                    return ResolvePathResult::empty(true);
                };
                if mod_data.is_crate_root() {
                    self.root_as_per_ns.clone()
                } else {
                    mod_data.as_per_ns()
                }
            }
            // Plain import or absolute path in 2015: crate-relative with fallback to extern
            // prelude (with the simplification in https://github.com/rust-lang/rust/issues/57745).
            PathKind::Absolute | PathKind::Plain
                if self.meta_data.edition == Edition::Edition2015
                    && (path_kind == PathKind::Absolute
                        || (path_kind == PathKind::Plain && mode == ResolveMode::Import)) =>
            {
                let first_segment = &path[first_segment_index];
                first_segment_index += 1;
                self.resolve_name_in_crate_root_or_extern_prelude(first_segment)
            }
            PathKind::Absolute => {
                let crate_name = &path[first_segment_index];
                first_segment_index += 1;
                let crate_id = self.extern_prelude.read().get(crate_name).copied();
                // `extern crate` declarations can add to the extern prelude.
                let Some(def_map) = crate_id.and_then(|id| self.get_def_map(id)) else {
                    return ResolvePathResult::empty(false);
                };
                def_map.root_as_per_ns.clone()
            }
            PathKind::Plain => {
                let first_segment = &path[first_segment_index];
                first_segment_index += 1;
                let with_legacy_macros = mode == ResolveMode::Import && path.len() == 1;
                self.resolve_name_in_module(containing_mod, first_segment, with_legacy_macros)
            }
        };

        let mut current_per_ns = first_segment_per_ns;
        let mut visited_other_crate = false;
        for segment in &path[first_segment_index..] {
            // TODO: It is not enough - we should also check that `it.visibility` is visible
            // inside `source_mod`.
            let mut candidates = current_per_ns
                .types
                .iter()
                .filter(|it| with_invisible_items || !it.visibility.is_invisible());
            let current_mod_as_vis_item = match (candidates.next(), candidates.next()) {
                (Some(single), None) => single,
                // We still have path segments left, but the path so far didn't resolve in the
                // types namespace => no resolution.
                _ => return ResolvePathResult::empty(false),
            };

            // Could be an inherent method call in UFCS form (`Struct::method`), or some other
            // kind of associated item.
            let Some(current_mod_data) = self.try_cast_to_mod_data(current_mod_as_vis_item, None)
            else {
                return ResolvePathResult::empty(true);
            };
            if current_mod_data.crate_ != self.crate_ {
                visited_other_crate = true;
            }

            current_per_ns = current_mod_data.get_visible_item(segment);
        }
        let result_per_ns = if with_invisible_items {
            current_per_ns
        } else {
            current_per_ns.filter_visibility(|it| !it.is_invisible())
        };
        ResolvePathResult {
            resolved_def: result_per_ns,
            reached_fixed_point: true,
            visited_other_crate,
        }
    }

    pub fn resolve_macro_call_to_macro_def_info(
        &self,
        containing_mod: &ModData,
        macro_path: &[SmolStr],
        macro_index: &MacroIndex,
    ) -> Option<MacroDefInfo> {
        if let [name] = macro_path
            && let Some(def_info) =
                containing_mod.resolve_macro_call_to_legacy_macro_def_info(name, macro_index)
        {
            return Some(def_info);
        }

        let per_ns = self.resolve_path_fp(
            containing_mod,
            macro_path,
            ResolveMode::Other,
            // because we expand only cfg-enabled macros
            false,
        );
        let [def_item] = per_ns.resolved_def.macros.as_slice() else {
            return None;
        };
        self.get_macro_info(def_item)
    }

    fn resolve_name_in_extern_prelude(&self, name: &str) -> PerNs {
        let crate_id = self.extern_prelude.read().get(name).copied();
        match crate_id.and_then(|id| self.get_def_map(id)) {
            Some(def_map) => def_map.root_as_per_ns.clone(),
            None => PerNs::EMPTY,
        }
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
        let result = self.do_resolve_name_in_module(mod_data, name, with_legacy_macros);
        let Some(context) = &mod_data.context else {
            return result;
        };
        let result_from_context = self.resolve_name_in_module(context, name, with_legacy_macros);
        result.or(&result_from_context)
    }

    fn do_resolve_name_in_module(
        &self,
        mod_data: &ModData,
        name: &str,
        with_legacy_macros: bool,
    ) -> PerNs {
        let from_legacy_macro = if with_legacy_macros {
            mod_data.get_first_legacy_macro(name).unwrap_or(PerNs::EMPTY)
        } else {
            PerNs::EMPTY
        };
        let from_scope = mod_data.get_visible_item(name);
        let from_extern_prelude = self.resolve_name_in_extern_prelude(name);
        let from_prelude = self.resolve_name_in_prelude(name);
        from_legacy_macro
            .or(&from_scope)
            .or(&from_extern_prelude)
            .or(&from_prelude)
    }

    fn resolve_name_in_crate_root_or_extern_prelude(&self, name: &str) -> PerNs {
        let from_crate_root = self.root.get_visible_item(name);
        let from_extern_prelude = self.resolve_name_in_extern_prelude(name);
        from_crate_root.or(&from_extern_prelude)
    }

    fn resolve_name_in_prelude(&self, name: &str) -> PerNs {
        let prelude = self.prelude.read().clone();
        match prelude {
            Some(prelude) => prelude.get_visible_item(name),
            None => PerNs::EMPTY,
        }
    }
}

impl ModData {
    fn resolve_macro_call_to_legacy_macro_def_info(
        &self,
        name: &str,
        macro_index: &MacroIndex,
    ) -> Option<MacroDefInfo> {
        let from_self = self
            .legacy_macros
            .read()
            .get(name)
            .and_then(|defs| defs.get_last_before(macro_index));
        from_self.or_else(|| {
            self.context
                .as_ref()?
                .resolve_macro_call_to_legacy_macro_def_info(name, macro_index)
        })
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
        let def = self.legacy_macros.read().get(name)?.first()?.clone();
        let visibility = match &def {
            // The macro was added from another crate using `#[macro_use] extern crate ...`, it
            // must be public.
            MacroDefInfo::Decl(decl) if !decl.has_macro_export => {
                self.root_mod_data().visibility_in_self()
            }
            _ => Visibility::Public,
        };
        let vis_item = VisItem::new(def.path().clone(), visibility, false, false, false);
        Some(PerNs::macros(vis_item))
    }
}

pub trait PathResolutionMacroDefInfoListExt {
    fn get_last_before(&self, macro_index: &MacroIndex) -> Option<MacroDefInfo>;
}

impl PathResolutionMacroDefInfoListExt for [MacroDefInfo] {
    fn get_last_before(&self, macro_index: &MacroIndex) -> Option<MacroDefInfo> {
        fn key(def: &MacroDefInfo) -> &[i32] {
            match def {
                MacroDefInfo::Decl(decl) => &decl.macro_index.indices,
                _ => &[0],
            }
        }
        let mut best: Option<&MacroDefInfo> = None;
        for def in self.iter().rev() {
            if let MacroDefInfo::Decl(decl) = def
                && decl.macro_index >= *macro_index
            {
                continue;
            }
            if best.is_none_or(|best| key(def) > key(best)) {
                best = Some(def);
            }
        }
        best.cloned()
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
        let mut exported = self.iter().filter(|it| it.has_macro_export(db));
        match (exported.next(), exported.next()) {
            (Some(single), None) => single.clone(),
            _ => self[0].clone(),
        }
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
    let first = path
        .first()
        .expect("invariant: a path has at least one segment");
    match first.as_str() {
        MACRO_DOLLAR_CRATE_IDENTIFIER => {
            match path.get(1).and_then(|it| it.parse::<u32>().ok()) {
                Some(crate_id) => PathInfo {
                    kind: PathKind::DollarCrate(CratePersistentId(crate_id)),
                    segments_to_skip: 2,
                },
                None => {
                    tracing::warn!(
                        target: RESOLVE_LOG,
                        "Invalid path starting with dollar crate: '{:?}'",
                        path
                    );
                    PathInfo {
                        kind: PathKind::Plain,
                        segments_to_skip: 0,
                    }
                }
            }
        }
        "crate" => PathInfo {
            kind: PathKind::Crate,
            segments_to_skip: 1,
        },
        "super" => {
            let level = path.iter().take_while(|it| *it == "super").count();
            PathInfo {
                kind: PathKind::Super(level),
                segments_to_skip: level,
            }
        }
        "self" => {
            if path.get(1).is_some_and(|it| it == "super") {
                let kind = get_path_kind(&path[1..]);
                PathInfo {
                    segments_to_skip: kind.segments_to_skip + 1,
                    ..kind
                }
            } else {
                PathInfo {
                    kind: PathKind::Super(0),
                    segments_to_skip: 1,
                }
            }
        }
        "" => PathInfo {
            kind: PathKind::Absolute,
            segments_to_skip: 1,
        },
        _ => PathInfo {
            kind: PathKind::Plain,
            segments_to_skip: 0,
        },
    }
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
