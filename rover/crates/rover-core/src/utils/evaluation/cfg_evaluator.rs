//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/evaluation/CfgEvaluator.kt
//!
//! Evaluation of `#[cfg]` predicates, see
//! <https://doc.rust-lang.org/reference/conditional-compilation.html>.

use std::ops::Not;
use std::sync::Arc;

use rover_base::openapiext::testmark::Testmark;
use rover_cargo::cargo::CfgOptions;
use rover_cargo::project::workspace::{FeatureState, PackageOrigin};
use rover_db::RoverDb;
use rover_db::cache::CacheNs;
use rustc_hash::FxHashMap;

use crate::crate_::Crate;
use crate::stubs::common::RsMetaItemPsiOrStub;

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

    fn evaluate_cfg_predicate(&self, cfg_predicate: CfgPredicate) -> ThreeValuedLogic {
        todo!()
    }

    fn evaluate_predicate(&self, predicate: &CfgPredicate) -> ThreeValuedLogic {
        todo!()
    }

    fn evaluate_name(&self, name: &str) -> ThreeValuedLogic {
        todo!()
    }

    fn evaluate_name_value(&self, name: &str, value: &str) -> ThreeValuedLogic {
        todo!()
    }

    fn evaluate_feature(&self, name: &str) -> ThreeValuedLogic {
        todo!()
    }

    /// The evaluator of the crate's own configuration, cached until the Rust structure changes.
    pub fn for_crate(db: &RoverDb, crate_: &dyn Crate) -> Arc<CfgEvaluator> {
        todo!()
    }

    fn for_crate_inner(db: &RoverDb, crate_: &dyn Crate) -> CfgEvaluator {
        todo!()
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

impl CfgPredicate {
    fn from_cfg_attributes<T: RsMetaItemPsiOrStub>(
        db: &RoverDb,
        cfg_attributes: impl Iterator<Item = T>,
    ) -> CfgPredicate {
        todo!()
    }

    fn from_meta_item<T: RsMetaItemPsiOrStub>(db: &RoverDb, meta_item: &T) -> CfgPredicate {
        todo!()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CfgTestmarks;

impl CfgTestmarks {
    pub const EVALUATES_TRUE: Testmark = Testmark::new("CfgTestmarks.EvaluatesTrue");
    pub const EVALUATES_FALSE: Testmark = Testmark::new("CfgTestmarks.EvaluatesFalse");
}
