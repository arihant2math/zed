//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/project/model/RsTestSourcesFilter.kt
//!
//! The split of code into test and production code, which find usages groups usages by.

use rover_cargo::project::workspace::TargetKind;
use rover_core::injected::RsDoctestLanguageInjectorRsElementExt;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{CfgUtilsExt, RsElementExt, RsFunctionExt};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;

/// Tells test code from production code.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsTestSourcesFilter;

impl RsTestSourcesFilter {
    /// Whether `element` is test code: code of a test or benchmark target, of a `#[test]` or
    /// `#[bench]` function, under `#[cfg(test)]`, or in a doctest. Elements expanded from macros
    /// belong to the code of the macro call.
    pub fn is_test_code(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        let in_test_target = element
            .containing_cargo_target(db)
            .is_some_and(|target| matches!(target.kind(), TargetKind::Test | TargetKind::Bench));
        in_test_target
            || element.is_doctest_injection(db)
            || element.is_under_cfg_test(db)
            || element.contexts(db).any(|context| {
                PsiNode::<RsFunction>::from_psi_node(context)
                    .is_some_and(|function| function.is_bench(db))
            })
    }
}
