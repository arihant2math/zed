//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/evaluation/CfgEvaluator.kt
//!
//! Evaluation of `#[cfg]` predicates, see
//! <https://doc.rust-lang.org/reference/conditional-compilation.html>.

use std::ops::Not;
use std::sync::Arc;

use rover_base::openapiext::testmark::Testmark;
use rover_base::stdext::HashCode;
use rover_cargo::cargo::CfgOptions;
use rover_cargo::project::workspace::{FeatureState, PackageOrigin};
use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs, Deps};
use rustc_hash::FxHashMap;

use crate::crate_::Crate;
use crate::psi::ext::RsMetaItemRsMetaItemPsiOrStubExt;
use crate::stubs::common::{RsMetaItemArgsPsiOrStub, RsMetaItemPsiOrStub};
use crate::stubs::index::RsCfgNotTestIndex;

/// Three-valued logic with the following rules:
/// - `!Unknown = Unknown`
/// - `True && Unknown = Unknown`
/// - `False && Unknown = False`
/// - `Unknown && Unknown = Unknown`
/// - `True || Unknown = True`
/// - `False || Unknown = Unknown`
/// - `Unknown || Unknown = Unknown`
///
/// See <https://en.wikipedia.org/wiki/Three-valued_logic>.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThreeValuedLogic {
    True,
    False,
    Unknown,
}

impl ThreeValuedLogic {
    pub fn is_true(self) -> bool {
        self == ThreeValuedLogic::True
    }

    pub fn is_false(self) -> bool {
        self == ThreeValuedLogic::False
    }

    pub fn from_boolean(value: bool) -> ThreeValuedLogic {
        if value {
            ThreeValuedLogic::True
        } else {
            ThreeValuedLogic::False
        }
    }

    pub fn and(self, other: ThreeValuedLogic) -> ThreeValuedLogic {
        match self {
            ThreeValuedLogic::True => other,
            ThreeValuedLogic::False => ThreeValuedLogic::False,
            ThreeValuedLogic::Unknown => {
                if other == ThreeValuedLogic::False {
                    ThreeValuedLogic::False
                } else {
                    ThreeValuedLogic::Unknown
                }
            }
        }
    }

    pub fn or(self, other: ThreeValuedLogic) -> ThreeValuedLogic {
        match self {
            ThreeValuedLogic::True => ThreeValuedLogic::True,
            ThreeValuedLogic::False => other,
            ThreeValuedLogic::Unknown => {
                if other == ThreeValuedLogic::True {
                    ThreeValuedLogic::True
                } else {
                    ThreeValuedLogic::Unknown
                }
            }
        }
    }
}

impl Not for ThreeValuedLogic {
    type Output = ThreeValuedLogic;

    fn not(self) -> ThreeValuedLogic {
        match self {
            ThreeValuedLogic::True => ThreeValuedLogic::False,
            ThreeValuedLogic::False => ThreeValuedLogic::True,
            ThreeValuedLogic::Unknown => ThreeValuedLogic::Unknown,
        }
    }
}

const SUPPORTED_NAME_OPTIONS: &[&str] = &["debug_assertions", "unix", "windows", "test", "doc"];

const SUPPORTED_NAME_VALUE_OPTIONS: &[&str] = &[
    "target_arch",
    "target_endian",
    "target_env",
    "target_family",
    "target_feature",
    "target_os",
    "target_pointer_width",
    "target_vendor",
];

const CRATE_CFG_EVALUATOR_KEY: CacheNs = CacheNs::new("CRATE_CFG_EVALUATOR_KEY");

/// Evaluates `cfg` predicates against the configuration of a crate.
///
/// Note that `options` can contain conflicting option values, i.e. it's possible to have both
/// `unix` and `windows` at the same time, see
/// <https://doc.rust-lang.org/reference/conditional-compilation.html#set-configuration-options>.
#[derive(Debug, Clone)]
pub struct CfgEvaluator {
    options: CfgOptions,
    features: FxHashMap<String, FeatureState>,
    origin: PackageOrigin,
    evaluate_unknown_cfg_to_false: bool,
    cfg_test_value: ThreeValuedLogic,
}

impl CfgEvaluator {
    pub fn new(
        options: CfgOptions,
        features: FxHashMap<String, FeatureState>,
        origin: PackageOrigin,
        evaluate_unknown_cfg_to_false: bool,
        cfg_test_value: ThreeValuedLogic,
    ) -> CfgEvaluator {
        CfgEvaluator {
            options,
            features,
            origin,
            evaluate_unknown_cfg_to_false,
            cfg_test_value,
        }
    }

    /// Evaluates the conjunction of the predicates of `cfg_attributes`, the `cfg` meta items
    /// of an item (e.g. `cfg(unix)` in `#[cfg(unix)]`).
    pub fn evaluate<T: RsMetaItemPsiOrStub>(
        &self,
        db: &RoverDb,
        cfg_attributes: impl Iterator<Item = T>,
    ) -> ThreeValuedLogic {
        self.evaluate_cfg_predicate(CfgPredicate::from_cfg_attributes(db, cfg_attributes))
    }

    /// Evaluates a single predicate, e.g. `unix` in `#[cfg(unix)]`.
    pub fn evaluate_condition<T: RsMetaItemPsiOrStub>(
        &self,
        db: &RoverDb,
        predicate: &T,
    ) -> ThreeValuedLogic {
        self.evaluate_cfg_predicate(CfgPredicate::from_meta_item(db, predicate))
    }

    /// Evaluates a predicate parsed from text, e.g. the argument of `cfg!(...)`.
    pub fn evaluate_parsed(
        &self,
        predicate: &rover_cargo::cargo::CfgPredicate,
    ) -> ThreeValuedLogic {
        self.evaluate_cfg_predicate(CfgPredicate::from(predicate))
    }

    /// A hash of everything the result of an evaluation depends on.
    pub fn config_hash(&self) -> HashCode {
        let mut name_options: Vec<&str> = self
            .options
            .name_options
            .iter()
            .map(String::as_str)
            .collect();
        name_options.sort_unstable();
        let mut key_value_options: Vec<(&str, Vec<&str>)> = self
            .options
            .key_value_options
            .iter()
            .map(|(key, values)| {
                let mut values: Vec<&str> = values.iter().map(String::as_str).collect();
                values.sort_unstable();
                (key.as_str(), values)
            })
            .collect();
        key_value_options.sort_unstable();
        let mut features: Vec<(&str, bool)> = self
            .features
            .iter()
            .map(|(name, state)| (name.as_str(), *state == FeatureState::Enabled))
            .collect();
        features.sort_unstable();
        HashCode::compute(&format!(
            "{name_options:?}{key_value_options:?}{features:?}{:?}{}{:?}",
            self.origin, self.evaluate_unknown_cfg_to_false, self.cfg_test_value
        ))
    }

    fn evaluate_cfg_predicate(&self, cfg_predicate: CfgPredicate) -> ThreeValuedLogic {
        let result = self.evaluate_predicate(&cfg_predicate);

        match result {
            ThreeValuedLogic::True => CfgTestmarks::EVALUATES_TRUE.hit(),
            ThreeValuedLogic::False => CfgTestmarks::EVALUATES_FALSE.hit(),
            ThreeValuedLogic::Unknown => {}
        }

        result
    }

    fn evaluate_predicate(&self, predicate: &CfgPredicate) -> ThreeValuedLogic {
        match predicate {
            CfgPredicate::All(list) => list.iter().fold(ThreeValuedLogic::True, |acc, pred| {
                acc.and(self.evaluate_predicate(pred))
            }),
            CfgPredicate::Any(list) => list.iter().fold(ThreeValuedLogic::False, |acc, pred| {
                acc.or(self.evaluate_predicate(pred))
            }),
            CfgPredicate::Not(single) => !self.evaluate_predicate(single),
            CfgPredicate::NameOption(name) => self.evaluate_name(name),
            CfgPredicate::NameValueOption { name, value } => self.evaluate_name_value(name, value),
            CfgPredicate::Error => ThreeValuedLogic::Unknown,
        }
    }

    fn evaluate_name(&self, name: &str) -> ThreeValuedLogic {
        // https://doc.rust-lang.org/nightly/unstable-book/language-features/cfg-panic.html
        if name == "cfg_panic" {
            return ThreeValuedLogic::Unknown;
        }

        if name == "test" {
            return self.cfg_test_value;
        }

        // BACKCOMPAT: rust 1.32 (there are standard macros under `cfg(rustdoc)`)
        if name == "rustdoc" && self.origin == PackageOrigin::Stdlib {
            return ThreeValuedLogic::Unknown;
        }

        if self.evaluate_unknown_cfg_to_false || SUPPORTED_NAME_OPTIONS.contains(&name) {
            ThreeValuedLogic::from_boolean(self.options.is_name_enabled(name))
        } else {
            ThreeValuedLogic::Unknown
        }
    }

    fn evaluate_name_value(&self, name: &str, value: &str) -> ThreeValuedLogic {
        if name == "feature" {
            return self.evaluate_feature(value);
        }

        if self.evaluate_unknown_cfg_to_false || SUPPORTED_NAME_VALUE_OPTIONS.contains(&name) {
            ThreeValuedLogic::from_boolean(self.options.is_name_value_enabled(name, value))
        } else {
            ThreeValuedLogic::Unknown
        }
    }

    fn evaluate_feature(&self, name: &str) -> ThreeValuedLogic {
        if self.origin == PackageOrigin::Stdlib {
            // We don't have info about std features
            return ThreeValuedLogic::Unknown;
        }

        match self.features.get(name) {
            Some(FeatureState::Enabled) => ThreeValuedLogic::True,
            Some(FeatureState::Disabled) => ThreeValuedLogic::False,
            None => {
                if self.options.is_name_value_enabled("feature", name) {
                    ThreeValuedLogic::True
                } else if self.evaluate_unknown_cfg_to_false {
                    ThreeValuedLogic::False
                } else {
                    ThreeValuedLogic::Unknown
                }
            }
        }
    }

    /// The evaluator of the crate's own configuration, cached until the Rust structure changes.
    pub fn for_crate(db: &RoverDb, crate_: &dyn Crate) -> Arc<CfgEvaluator> {
        match crate_.id() {
            Some(id) => db.cached(
                CacheKey::new(CRATE_CFG_EVALUATOR_KEY, id),
                Deps::RUST_STRUCTURE,
                || Arc::new(CfgEvaluator::for_crate_inner(db, crate_)),
            ),
            None => Arc::new(CfgEvaluator::for_crate_inner(db, crate_)),
        }
    }

    fn for_crate_inner(db: &RoverDb, crate_: &dyn Crate) -> CfgEvaluator {
        // `cfg(test)` evaluates to true only if there are no `cfg(not(test))` in the package
        let cfg_test = match crate_.origin() {
            PackageOrigin::Stdlib | PackageOrigin::StdlibDependency => ThreeValuedLogic::False,

            PackageOrigin::Dependency => ThreeValuedLogic::from_boolean(
                crate_
                    .cargo_target()
                    .is_some_and(|target| !RsCfgNotTestIndex::has_cfg_not_test(db, target.pkg())),
            ),

            // TODO Provide cfg(test) switching for workspace packages
            PackageOrigin::Workspace => ThreeValuedLogic::Unknown,
        };

        CfgEvaluator::for_crate_with_evaluate_unknown_cfg_to_false(
            crate_,
            crate_.evaluate_unknown_cfg_to_false(),
            cfg_test,
        )
    }

    pub fn for_crate_with_evaluate_unknown_cfg_to_false(
        crate_: &dyn Crate,
        evaluate_unknown_cfg_to_false: bool,
        cfg_test_value: ThreeValuedLogic,
    ) -> CfgEvaluator {
        CfgEvaluator::new(
            crate_.cfg_options().clone(),
            crate_.features().clone(),
            crate_.origin(),
            evaluate_unknown_cfg_to_false,
            cfg_test_value,
        )
    }
}

/// A configuration predicate.
#[derive(Debug, Clone, PartialEq, Eq)]
enum CfgPredicate {
    NameOption(String),
    NameValueOption { name: String, value: String },
    All(Vec<CfgPredicate>),
    Any(Vec<CfgPredicate>),
    Not(Box<CfgPredicate>),
    Error,
}

impl From<&rover_cargo::cargo::CfgPredicate> for CfgPredicate {
    fn from(predicate: &rover_cargo::cargo::CfgPredicate) -> CfgPredicate {
        use rover_cargo::cargo::CfgPredicate as Parsed;
        let list = |list: &[Parsed]| list.iter().map(CfgPredicate::from).collect();
        match predicate {
            Parsed::NameOption(name) => CfgPredicate::NameOption(name.clone()),
            Parsed::NameValueOption(name, value) => CfgPredicate::NameValueOption {
                name: name.clone(),
                value: value.clone(),
            },
            Parsed::All(predicates) => CfgPredicate::All(list(predicates)),
            Parsed::Any(predicates) => CfgPredicate::Any(list(predicates)),
            Parsed::Not(predicate) => CfgPredicate::Not(Box::new(CfgPredicate::from(&**predicate))),
        }
    }
}

impl CfgPredicate {
    fn from_cfg_attributes<T: RsMetaItemPsiOrStub>(
        db: &RoverDb,
        cfg_attributes: impl Iterator<Item = T>,
    ) -> CfgPredicate {
        // `unix` in `#[cfg(unix)]`
        let mut cfg_predicates: Vec<CfgPredicate> = cfg_attributes
            .filter_map(|it| it.meta_item_args_list(db).into_iter().next())
            .map(|it| CfgPredicate::from_meta_item(db, &it))
            .collect();

        if cfg_predicates.len() == 1 {
            cfg_predicates.remove(0)
        } else {
            CfgPredicate::All(cfg_predicates)
        }
    }

    fn from_meta_item<T: RsMetaItemPsiOrStub>(db: &RoverDb, meta_item: &T) -> CfgPredicate {
        let args = meta_item.meta_item_args(db);
        let name = meta_item.name(db);
        let value = meta_item.value(db);

        match (args, name, value) {
            // e.g. `#[cfg(any(foo, bar))]`
            (Some(args), name, _) => {
                let mut predicates: Vec<CfgPredicate> = args
                    .meta_item_list(db)
                    .iter()
                    .map(|it| CfgPredicate::from_meta_item(db, it))
                    .collect();
                match name.as_deref() {
                    Some("all") => CfgPredicate::All(predicates),
                    Some("any") => CfgPredicate::Any(predicates),
                    Some("not") if predicates.len() == 1 => {
                        CfgPredicate::Not(Box::new(predicates.remove(0)))
                    }
                    Some("not") => CfgPredicate::Not(Box::new(CfgPredicate::Error)),
                    _ => CfgPredicate::Error,
                }
            }

            // e.g. `#[cfg(target_os = "macos")]` or `#[cfg(feature = "my_feature")]`
            (None, Some(name), Some(value)) => CfgPredicate::NameValueOption {
                name: name.to_string(),
                value,
            },

            // e.g. `#[cfg(unix)]`
            (None, Some(name), None) => CfgPredicate::NameOption(name.to_string()),

            (None, None, _) => CfgPredicate::Error,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CfgTestmarks;

impl CfgTestmarks {
    pub const EVALUATES_TRUE: Testmark = Testmark::new("CfgTestmarks.EvaluatesTrue");
    pub const EVALUATES_FALSE: Testmark = Testmark::new("CfgTestmarks.EvaluatesFalse");
}
