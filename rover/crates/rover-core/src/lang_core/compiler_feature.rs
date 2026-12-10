//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/CompilerFeature.kt

use std::fmt;
use std::sync::LazyLock;

use rover_base::bundle::{COMPILER_FEATURES_JSON, RsBundle};
use rover_db::RoverDb;
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::SyntaxElement;
use rustc_hash::FxHashMap;
use semver::Version;
use serde::Deserialize;
use smol_str::SmolStr;

use crate::crate_::CrateExt;
use crate::psi::element::{AnyRsElement, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{
    RsDocAndAttributeOwnerCfgEvaluatorExt, RsElementExt, RsMetaItemRsMetaItemPsiOrStubExt,
};
use crate::stubs::common::RsMetaItemPsiOrStub;
use crate::stubs::index::RsFeatureIndex;
use crate::utils::evaluation::CfgEvaluator;
use crate::utils::rs_diagnostic::{
    FixDescriptor, RsDiagnostic, RsDiagnosticKind, RsDiagnosticRsElementExt,
};

/// A language feature of the compiler together with its stability state, as listed in
/// `compiler-info/compiler-features.json`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "CompilerFeatureJson")]
pub struct CompilerFeature {
    pub name: SmolStr,
    pub state: FeatureState,
    pub since: Option<Version>,
}

#[derive(Deserialize)]
struct CompilerFeatureJson {
    name: String,
    state: FeatureState,
    since: String,
}

impl TryFrom<CompilerFeatureJson> for CompilerFeature {
    type Error = semver::Error;

    fn try_from(json: CompilerFeatureJson) -> Result<CompilerFeature, semver::Error> {
        Ok(CompilerFeature::new(
            json.name.into(),
            json.state,
            Some(Version::parse(&json.since)?),
        ))
    }
}

const COMPILER_FEATURES_PATH: &str = "compiler-info/compiler-features.json";

static KNOWN_FEATURES: LazyLock<FxHashMap<SmolStr, CompilerFeature>> =
    LazyLock::new(read_features_from_resources);

static LET_CHAINS_BEFORE_EDITION_2024: LazyLock<CompilerFeature> = LazyLock::new(|| {
    CompilerFeature::new(
        SmolStr::new_static("let_chains"),
        FeatureState::Active,
        Some(Version::new(1, 37, 0)),
    )
});

static PRECISE_CAPTURING: LazyLock<CompilerFeature> =
    LazyLock::new(|| accepted_feature("precise_capturing", Version::new(1, 82, 0)));

static PRECISE_CAPTURING_IN_TRAITS: LazyLock<CompilerFeature> =
    LazyLock::new(|| accepted_feature("precise_capturing_in_traits", Version::new(1, 87, 0)));

/// The feature `name` of `compiler-features.json`, or a feature accepted in rustc `since` if the
/// file does not list it yet.
fn accepted_feature(name: &'static str, since: Version) -> CompilerFeature {
    CompilerFeature::find(name).cloned().unwrap_or_else(|| {
        CompilerFeature::new(
            SmolStr::new_static(name),
            FeatureState::Accepted,
            Some(since),
        )
    })
}

fn read_features_from_resources() -> FxHashMap<SmolStr, CompilerFeature> {
    let features: Vec<CompilerFeature> = match serde_json::from_str(COMPILER_FEATURES_JSON) {
        Ok(features) => features,
        Err(error) => {
            tracing::error!("Can't read `{COMPILER_FEATURES_PATH}`: {error}");
            Vec::new()
        }
    };
    features
        .into_iter()
        .map(|feature| (feature.name.clone(), feature))
        .collect()
}

/// The [`NodeKey`] of a node or a token.
fn element_key(element: &SyntaxElement) -> NodeKey {
    NodeKey::new(
        element.tree_id(),
        SyntaxNodePtr {
            raw_kind: element.kind(),
            range: element.text_range(),
        },
    )
}

macro_rules! known_features {
    ($($fn_name:ident => $feature_name:literal,)+) => {
        impl CompilerFeature {
            $(
                pub fn $fn_name() -> &'static CompilerFeature {
                    CompilerFeature::get($feature_name)
                }
            )+
        }
    };
}

known_features! {
    abi_amdgpu_kernel => "abi_amdgpu_kernel",
    abi_avr_interrupt => "abi_avr_interrupt",
    abi_c_cmse_nonsecure_call => "abi_c_cmse_nonsecure_call",
    abi_cmse_nonsecure_call => "abi_cmse_nonsecure_call",
    abi_custom => "abi_custom",
    abi_efiapi => "abi_efiapi",
    abi_gpu_kernel => "abi_gpu_kernel",
    abi_msp430_interrupt => "abi_msp430_interrupt",
    abi_ptx => "abi_ptx",
    abi_riscv_interrupt => "abi_riscv_interrupt",
    abi_swift => "abi_swift",
    abi_thiscall => "abi_thiscall",
    abi_unadjusted => "abi_unadjusted",
    abi_vectorcall => "abi_vectorcall",
    abi_x86_interrupt => "abi_x86_interrupt",
    adt_const_params => "adt_const_params",
    arbitrary_enum_discriminant => "arbitrary_enum_discriminant",
    associated_type_defaults => "associated_type_defaults",
    box_patterns => "box_patterns",
    box_syntax => "box_syntax",
    c_str_literal => "c_str_literals",
    c_unwind => "c_unwind",
    c_variadic => "c_variadic",
    cmse_nonsecure_entry => "cmse_nonsecure_entry",
    const_closures => "const_closures",
    const_fn_trait_bound => "const_fn_trait_bound",
    const_generics_defaults => "const_generics_defaults",
    const_refs_to_static => "const_refs_to_static",
    const_trait_impl => "const_trait_impl",
    coroutines => "coroutines",
    crate_in_paths => "crate_in_paths",
    decl_macro => "decl_macro",
    exclusive_range_pattern => "exclusive_range_pattern",
    extern_crate_self => "extern_crate_self",
    extern_types => "extern_types",
    format_args_capture => "format_args_capture",
    generators => "generators",
    generic_associated_types => "generic_associated_types",
    half_open_range_patterns => "half_open_range_patterns",
    if_let_guard => "if_let_guard",
    if_while_or_patterns => "if_while_or_patterns",
    inherent_associated_types => "inherent_associated_types",
    inline_const => "inline_const",
    inline_const_pat => "inline_const_pat",
    intrinsics => "intrinsics",
    irrefutable_let_patterns => "irrefutable_let_patterns",
    label_break_value => "label_break_value",
    let_else => "let_else",
    link_llvm_intrinsics => "link_llvm_intrinsics",
    min_const_generics => "min_const_generics",
    non_modrs_mods => "non_modrs_mods",
    or_patterns => "or_patterns",
    param_attrs => "param_attrs",
    platform_intrinsics => "platform_intrinsics",
    raw_ref_op => "raw_ref_op",
    return_position_impl_trait_in_trait => "return_position_impl_trait_in_trait",
    rust_cold_cc => "rust_cold_cc",
    rust_preserve_none_cc => "rust_preserve_none_cc",
    rust_tail_cc => "rust_tail_cc",
    slice_patterns => "slice_patterns",
    start => "start",
    unboxed_closures => "unboxed_closures",
    wasm_abi => "wasm_abi",
}

impl CompilerFeature {
    pub fn new(name: SmolStr, state: FeatureState, since: Option<Version>) -> CompilerFeature {
        CompilerFeature { name, state, since }
    }

    /// Whether the feature can be used at `element`: available since the rustc version of the
    /// project, enabled by a `#![feature]` attribute of the crate, or neither.
    pub fn availability(&self, db: &RoverDb, element: &impl PsiElement) -> FeatureAvailability {
        let Some(rs_element) = element.ancestor_or_self::<AnyRsElement>(db) else {
            return FeatureAvailability::Unknown;
        };
        let Some(version) = rs_element
            .cargo_project(db)
            .and_then(|project| project.rustc_info().and_then(|info| info.version.clone()))
        else {
            return FeatureAvailability::Unknown;
        };

        let is_since_reached = self.since.as_ref().is_none_or(|since| {
            let current = &version.semver;
            (current.major, current.minor, current.patch)
                >= (since.major, since.minor, since.patch)
        });
        if is_since_reached {
            match self.state {
                FeatureState::Accepted => return FeatureAvailability::Available,
                FeatureState::Removed => return FeatureAvailability::Removed,
                _ => {}
            }
        }

        if !rs_element.are_unstable_features_available(db, &version) {
            return FeatureAvailability::NotAvailable;
        }

        let Some(crate_) = rs_element.containing_crate(db).as_not_fake() else {
            return FeatureAvailability::Unknown;
        };
        let cfg_evaluator = CfgEvaluator::for_crate(db, &*crate_);
        let attrs = RsFeatureIndex::get_feature_attributes(db, &self.name)
            .into_iter()
            .filter(|attr| *attr.containing_crate(db) == *crate_)
            .filter_map(|attr| attr.meta_item(db))
            .collect();
        let possible_feature_attrs = cfg_evaluator.expand_cfg_attrs(db, attrs);

        for feature_attr in possible_feature_attrs {
            if feature_attr.name(db).as_deref() != Some("feature") {
                continue;
            }
            let has_feature = feature_attr
                .meta_item_args_list(db)
                .iter()
                .any(|feature| feature.name(db).as_deref() == Some(&*self.name));
            if has_feature {
                return FeatureAvailability::Available;
            }
        }
        FeatureAvailability::CanBeAdded
    }

    /// Reports `element` if the feature is experimental or removed at its position.
    pub fn check(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        presentable_feature_name: &str,
        experimental_fixes: Vec<FixDescriptor>,
        removed_fixes: Vec<FixDescriptor>,
    ) -> Option<RsDiagnostic> {
        self.check_with_end_element(
            db,
            element,
            None,
            RsBundle::message(
                "inspection.message.experimental",
                &[&presentable_feature_name],
            ),
            RsBundle::message(
                "inspection.message.has.been.removed2",
                &[&presentable_feature_name],
            ),
            experimental_fixes,
            removed_fixes,
        )
    }

    /// Reports the range from `start_element` to `end_element` if the feature is experimental or
    /// removed at the position of `start_element`.
    #[allow(clippy::too_many_arguments)]
    pub fn check_with_end_element(
        &self,
        db: &RoverDb,
        start_element: &SyntaxElement,
        end_element: Option<&SyntaxElement>,
        experimental_message: String,
        removed_message: String,
        experimental_fixes: Vec<FixDescriptor>,
        removed_fixes: Vec<FixDescriptor>,
    ) -> Option<RsDiagnostic> {
        self.get_diagnostic(
            db,
            start_element,
            end_element,
            experimental_message,
            removed_message,
            experimental_fixes,
            removed_fixes,
        )
    }

    /// `AddFeatureAttributeFix`: adds `#![feature(<name>)]` to the crate root of `element`.
    pub fn add_feature_fix(&self, element: NodeKey) -> FixDescriptor {
        FixDescriptor::AddFeatureAttribute {
            feature_name: self.name.clone(),
            element,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn get_diagnostic(
        &self,
        db: &RoverDb,
        start_element: &SyntaxElement,
        end_element: Option<&SyntaxElement>,
        experimental_message: String,
        removed_message: String,
        experimental_fixes: Vec<FixDescriptor>,
        removed_fixes: Vec<FixDescriptor>,
    ) -> Option<RsDiagnostic> {
        let owner = match start_element {
            SyntaxElement::Node(node) => node.clone(),
            SyntaxElement::Token(token) => token.parent()?,
        };
        let start = element_key(start_element);
        let end = end_element.map(element_key);
        let kind = match self.availability(db, &PsiNode::new(RsNode::from(owner))) {
            FeatureAvailability::NotAvailable => RsDiagnosticKind::ExperimentalFeature {
                message: experimental_message,
                fixes: experimental_fixes,
            },
            FeatureAvailability::CanBeAdded => {
                let mut fixes = experimental_fixes;
                fixes.push(self.add_feature_fix(start));
                RsDiagnosticKind::ExperimentalFeature {
                    message: experimental_message,
                    fixes,
                }
            }
            FeatureAvailability::Removed => RsDiagnosticKind::RemovedFeature {
                message: removed_message,
                fixes: removed_fixes,
            },
            FeatureAvailability::Available | FeatureAvailability::Unknown => return None,
        };
        Some(RsDiagnostic::with_end_element(start, end, kind))
    }

    /// `let_chains` as rustc applies it to `let` chains in edition 2024 and later, where it is
    /// stable since Rust 1.88.
    pub fn let_chains_edition_2024() -> &'static CompilerFeature {
        CompilerFeature::get("let_chains")
    }

    /// `let_chains` as rustc applies it to `let` expressions in older editions and outside of
    /// `if`/`while` conditions, where they are still unstable.
    pub fn let_chains() -> &'static CompilerFeature {
        &LET_CHAINS_BEFORE_EDITION_2024
    }

    /// `use<..>` bounds of return position `impl Trait`, stable since Rust 1.82.
    pub fn precise_capturing() -> &'static CompilerFeature {
        &PRECISE_CAPTURING
    }

    /// `use<..>` bounds of `impl Trait` in traits and trait impls, stable since Rust 1.87.
    pub fn precise_capturing_in_traits() -> &'static CompilerFeature {
        &PRECISE_CAPTURING_IN_TRAITS
    }

    pub fn find(feature_name: &str) -> Option<&'static CompilerFeature> {
        KNOWN_FEATURES.get(feature_name)
    }

    fn get(name: &str) -> &'static CompilerFeature {
        KNOWN_FEATURES.get(name).unwrap_or_else(|| {
            panic!("invariant: `{name}` is listed in `{COMPILER_FEATURES_PATH}`")
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FeatureState {
    /// Represents active features that are currently being implemented or
    /// currently being considered for addition/removal.
    /// Such features can be used only with nightly compiler with the corresponding feature attribute
    Active,

    /// Represents incomplete features that may not be safe to use and/or cause compiler crashes.
    /// Such features can be used only with nightly compiler with the corresponding feature attribute
    Incomplete,

    /// Those language feature has since been Accepted (it was once Active)
    /// so such language features can be used with stable/beta compiler since some version
    /// without any additional attributes
    Accepted,

    /// Represents unstable features which have since been removed (it was once Active)
    Removed,

    /// Represents stable features which have since been removed (it was once Accepted)
    Stabilized,
}

impl fmt::Display for FeatureState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FeatureState::Active => "active",
            FeatureState::Incomplete => "incomplete",
            FeatureState::Accepted => "accepted",
            FeatureState::Removed => "removed",
            FeatureState::Stabilized => "stabilized",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FeatureAvailability {
    Available,
    CanBeAdded,
    NotAvailable,
    Removed,
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_features_are_read_from_resources() {
        let feature = CompilerFeature::c_str_literal();
        assert_eq!(feature.name, "c_str_literals");
        let let_else = CompilerFeature::let_else();
        assert_eq!(let_else.state, FeatureState::Accepted);
        assert_eq!(let_else.since, Some(Version::new(1, 65, 0)));
        assert!(CompilerFeature::find("no_such_feature").is_none());
        assert_eq!(FeatureState::Incomplete.to_string(), "incomplete");
    }

    #[test]
    fn features_stabilized_since_rust_1_72() {
        for (name, since) in [
            ("c_str_literals", (1, 77)),
            ("async_fn_in_trait", (1, 75)),
            ("return_position_impl_trait_in_trait", (1, 75)),
            ("inline_const", (1, 79)),
            ("diagnostic_namespace", (1, 78)),
            ("associated_type_bounds", (1, 79)),
            ("lint_reasons", (1, 81)),
            ("raw_ref_op", (1, 82)),
            ("precise_capturing", (1, 82)),
            ("min_exhaustive_patterns", (1, 82)),
            ("const_refs_to_static", (1, 83)),
            ("const_mut_refs", (1, 83)),
            ("expr_fragment_specifier_2024", (1, 83)),
            ("unsafe_extern_blocks", (1, 82)),
            ("unsafe_attributes", (1, 82)),
            ("async_closure", (1, 85)),
            ("trait_upcasting", (1, 86)),
            ("let_chains", (1, 88)),
            ("cfg_boolean_literals", (1, 88)),
            ("generic_arg_infer", (1, 89)),
            ("c_variadic", (1, 99)),
            ("c_unwind", (1, 81)),
            ("abi_thiscall", (1, 73)),
        ] {
            let feature = CompilerFeature::find(name).expect(name);
            assert_eq!(feature.state, FeatureState::Accepted, "{name}");
            assert_eq!(
                feature.since,
                Some(Version::new(since.0, since.1, 0)),
                "{name}"
            );
        }
        assert_eq!(
            CompilerFeature::let_chains_edition_2024().state,
            FeatureState::Accepted
        );
        assert_eq!(CompilerFeature::let_chains().state, FeatureState::Active);
        assert_eq!(
            CompilerFeature::find("platform_intrinsics").map(|it| it.state),
            Some(FeatureState::Removed)
        );
    }
}
