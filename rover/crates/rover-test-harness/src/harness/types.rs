//! Type inference test bases: typification, type rendering, `needs_drop`, trait object regions,
//! adjustments, memory categorization and liveness.

use std::collections::BTreeSet;

use rover_core::utils::evaluation::ThreeValuedLogic;

use crate::file_tree::file_tree_from_text;
use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::{
    AdjustedElement, AdjustmentInfo, AdjustmentKind, CmtInfo, LivenessAtPathExpr, LivenessElement,
    TypeRenderMode, expect_hook,
};

test_base!(
    /// `RsTypificationTestBase`.
    RsTypificationTestBase {}
);

impl Default for RsTypificationTestBase {
    fn default() -> Self {
        RsTypificationTestBase::new()
    }
}

impl RsTypificationTestBase {
    pub fn new() -> RsTypificationTestBase {
        RsTypificationTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `testExpr(code)`: the expression at `//^ type1 | type2` has one of the types, there
    /// are no inference errors and all expressions are typified.
    #[track_caller]
    pub fn test_expr(&self, code: &str) {
        self.test_expr_with(code, "", false);
    }

    #[track_caller]
    pub fn test_expr_with(&self, code: &str, description: &str, allow_errors: bool) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            check_typification(fixture, description, allow_errors);
        });
    }

    /// `stubOnlyTypeInfer`.
    #[track_caller]
    pub fn stub_only_type_infer(&self, code: &str) {
        self.stub_only_type_infer_with(code, "", false);
    }

    #[track_caller]
    pub fn stub_only_type_infer_with(&self, code: &str, description: &str, allow_errors: bool) {
        let tree = file_tree_from_text(code);
        self.base.run(|fixture| {
            let project = fixture.create_and_open_file_with_caret_marker(&tree);
            let caret_file = project.file_with_caret().to_owned();
            fixture.check_ast_not_loaded(move |path| !path.as_str().ends_with(&caret_file));
            check_typification(fixture, description, allow_errors);
        });
    }

    /// `RsTypeResolvingTest.testType`: the type reference at `//^ type` has the type, both as
    /// written and as reconstructed from its `pathPsiSubst` rendering.
    #[track_caller]
    pub fn test_type(&self, code: &str, mode: TypeRenderMode, normalize: bool) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let marker = fixture.find_marker("^");
            let hooks = fixture.hooks();
            let types = expect_hook(hooks.type_reference_types_at(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
                normalize,
                mode,
            ))
            .unwrap_or_else(|| panic!("No RsTypeReference at the `//^` marker"));
            let expected = marker.data.as_str();
            assert!(types.ty == expected, "{} != {expected}", types.ty);
            if let Some(reconstructed) = types.reconstructed {
                assert!(reconstructed == expected, "{reconstructed} != {expected}");
            }
        });
    }
}

test_base!(
    /// `RsShortTypeRenderingTest`.
    RsShortTypeRenderingTestBase {}
);

impl Default for RsShortTypeRenderingTestBase {
    fn default() -> Self {
        RsShortTypeRenderingTestBase::new()
    }
}

impl RsShortTypeRenderingTestBase {
    pub fn new() -> RsShortTypeRenderingTestBase {
        RsShortTypeRenderingTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `testShortTypeExpr(code)`: the `shortPresentableText` of the type of the expression at
    /// `//^ type` is `type`.
    #[track_caller]
    pub fn test_short_type_expr(&self, code: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let marker = fixture.find_marker("^");
            let actual = expect_hook(fixture.hooks().expr_short_type_at(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
            ))
            .unwrap_or_else(|| panic!("No RsExpr at the `//^` marker"));
            assert_eq!(marker.data, actual);
        });
    }
}

test_base!(
    /// `RsNeedsDropTest`.
    RsNeedsDropTestBase {}
);

impl Default for RsNeedsDropTestBase {
    fn default() -> Self {
        RsNeedsDropTestBase::new()
    }
}

impl RsNeedsDropTestBase {
    pub fn new() -> RsNeedsDropTestBase {
        RsNeedsDropTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, beforeCode)`: whether the raw type of the type reference at
    /// `//^ needs_drop`, `//^ !needs_drop` or `//^ ?needs_drop` needs drop, with `Copy`, `Drop`
    /// and a `Droppable` struct implementing `Drop` declared between `before_code` and `code`.
    #[track_caller]
    pub fn do_test(&self, code: &str, before_code: &str) {
        let full_test_code = format!(
            "
            {before_code}

            #[lang = \"copy\"]   pub trait Copy {{}}
            #[lang = \"drop\"]   pub trait Drop {{}}

            struct Droppable;
            impl Drop for Droppable {{}}

            {code}
        "
        );
        self.base.run(|fixture| {
            fixture.inline_main(&full_test_code);
            let marker = fixture.find_marker("^");
            let expected = match marker.data.as_str() {
                "needs_drop" => ThreeValuedLogic::True,
                "!needs_drop" => ThreeValuedLogic::False,
                "?needs_drop" => ThreeValuedLogic::Unknown,
                data => panic!("Unknown marker: `{data}`"),
            };
            let hooks = fixture.hooks();
            let needs_drop = expect_hook(hooks.type_reference_needs_drop_at(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
            ))
            .unwrap_or_else(|| panic!("No RsTypeReference at the `//^` marker"));
            let message = match expected {
                ThreeValuedLogic::True => "Type needs drop",
                ThreeValuedLogic::False => "Type does not need drop",
                ThreeValuedLogic::Unknown => "Unknown if type needs drop",
            };
            assert!(expected == needs_drop, "{message} but was {needs_drop:?}");
        });
    }
}

test_base!(
    /// `RsTyTraitObjectRegionTest`.
    RsTyTraitObjectRegionTestBase {}
);

impl Default for RsTyTraitObjectRegionTestBase {
    fn default() -> Self {
        RsTyTraitObjectRegionTestBase::new()
    }
}

impl RsTyTraitObjectRegionTestBase {
    pub fn new() -> RsTyTraitObjectRegionTestBase {
        RsTyTraitObjectRegionTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code)`: the region of the first trait object in the raw type of the type
    /// reference at `//^ region` is `region`.
    #[track_caller]
    pub fn do_test(&self, code: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let marker = fixture.find_marker("^");
            let hooks = fixture.hooks();
            let actual_region = expect_hook(hooks.type_reference_trait_object_region_at(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
            ))
            .unwrap_or_else(|| panic!("No RsTypeReference at the `//^` marker"))
            .unwrap_or_else(|| panic!("No TyTraitObject in the type at the `//^` marker"));
            let expected_region = marker.data.as_str();
            assert!(
                actual_region == expected_region,
                "{actual_region} != {expected_region}"
            );
        });
    }
}

#[track_caller]
fn check_typification(fixture: &TestFixture, description: &str, allow_errors: bool) {
    let marker = fixture.find_marker("^");
    let expected: Vec<&str> = marker.data.split('|').map(str::trim).collect();
    let hooks = fixture.hooks();
    let (db, file) = (fixture.db(), fixture.file_id());
    let follow_macro_expansions = fixture.config().follow_macro_expansions;
    let ty = expect_hook(hooks.expr_type_at(db, file, marker.offset, follow_macro_expansions))
        .expect("No expression at the `//^` marker");
    assert!(
        expected.contains(&ty.as_str()),
        "Type mismatch. Expected one of {expected:?}, found: {ty}. {description}"
    );
    if !allow_errors {
        let errors = expect_hook(hooks.inference_errors(db, file));
        assert!(
            errors.is_empty(),
            "Detected errors during type inference: \n{}",
            errors
                .iter()
                .map(|it| format!("\t{it}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    let untypified = expect_hook(hooks.untypified_expressions(db, file));
    assert!(
        untypified.is_empty(),
        "Some expressions are not typified during type inference: \n{}\nNote: All `RsExpr`s must be typified during type inference",
        untypified
            .iter()
            .map(|it| format!("\tAt `{it}`"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

test_base!(
    /// The checks of `RsAdjustmentTest`.
    RsAdjustmentTestBase {}
);

impl Default for RsAdjustmentTestBase {
    fn default() -> Self {
        RsAdjustmentTestBase::new()
    }
}

impl RsAdjustmentTestBase {
    pub fn new() -> RsAdjustmentTestBase {
        RsAdjustmentTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `testExpr(code)`: the expression at `//^ adj1, adj2` has exactly these adjustments.
    #[track_caller]
    pub fn test_expr(&self, code: &str) {
        self.check(code, AdjustedElement::Expr);
    }

    /// `testFieldShorthand(code)`: like [`RsAdjustmentTestBase::test_expr`] for the struct
    /// literal field at the marker.
    #[track_caller]
    pub fn test_field_shorthand(&self, code: &str) {
        self.check(code, AdjustedElement::StructLiteralField);
    }

    #[track_caller]
    fn check(&self, code: &str, element: AdjustedElement) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let marker = fixture.find_marker("^");
            let adjustments = expect_hook(fixture.hooks().adjustments_at(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
                element,
            ))
            .unwrap_or_else(|| panic!("No {element:?} at the `//^` marker"));
            let actual = adjustments
                .iter()
                .map(render_adjustment)
                .collect::<Vec<_>>()
                .join("\n");
            assert_eq!(marker.data.replace("), ", ")\n"), actual);
        });
    }
}

test_base!(
    /// The checks of `RsMemoryCategorizationTest`.
    RsMemoryCategorizationTestBase {}
);

impl Default for RsMemoryCategorizationTestBase {
    fn default() -> Self {
        RsMemoryCategorizationTestBase::new()
    }
}

impl RsMemoryCategorizationTestBase {
    pub fn new() -> RsMemoryCategorizationTestBase {
        RsMemoryCategorizationTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `testExpr(code, description)`: the expression at `//^ Category, MutabilityCategory`
    /// has this memory categorization.
    #[track_caller]
    pub fn test_expr(&self, code: &str, description: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let marker = fixture.find_marker("^");
            let cmt = expect_hook(fixture.hooks().expr_cmt_at(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
            ))
            .unwrap_or_else(|| panic!("No RsExpr at the `//^` marker"));
            let actual = render_cmt(cmt);
            assert!(
                actual == marker.data,
                "Category mismatch. Expected: {}, found: {actual}. {description}",
                marker.data
            );
        });
    }
}

test_base!(
    /// `RsLivenessTest`: the path expressions at the `//^` markers are exactly the last usages
    /// of the single binding of their function.
    RsLivenessTestBase {}
);

impl Default for RsLivenessTestBase {
    fn default() -> Self {
        RsLivenessTestBase::new()
    }
}

impl RsLivenessTestBase {
    pub fn new() -> RsLivenessTestBase {
        RsLivenessTestBase {
            base: RsTestBase::new(),
        }
    }

    #[track_caller]
    pub fn check(&self, code: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let markers = fixture.find_markers("^");
            let at_markers: Vec<LivenessAtPathExpr> = markers
                .iter()
                .map(|marker| {
                    expect_hook(fixture.hooks().liveness_at_path_expr(
                        fixture.db(),
                        fixture.file_id(),
                        marker.offset,
                    ))
                    .unwrap_or_else(|| panic!("No RsPathExpr at the `//^ {}` marker", marker.data))
                })
                .collect();
            let first = at_markers.first().expect("No `//^` markers");
            let last_usages = first
                .last_usages
                .as_ref()
                .expect("The function has no liveness");
            let [last_usages] = last_usages.as_slice() else {
                panic!(
                    "Expected last usages of a single binding, got {}",
                    last_usages.len()
                );
            };

            let expected = distinct_elements(at_markers.iter().map(|it| &it.path_expr));
            let actual = distinct_elements(last_usages.iter());
            let identities = |elements: &[&LivenessElement]| {
                elements
                    .iter()
                    .map(|it| (it.range, it.kind))
                    .collect::<BTreeSet<_>>()
            };
            if identities(&expected) != identities(&actual) {
                let stmts_text = |elements: &[&LivenessElement]| {
                    elements
                        .iter()
                        .map(|it| {
                            it.expr_stmt_text.clone().unwrap_or_else(|| {
                                panic!("No RsExprStmt around the element at {:?}", it.range)
                            })
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                assert_eq!(stmts_text(&expected), stmts_text(&actual));
                let identities = |elements: &[&LivenessElement]| {
                    elements
                        .iter()
                        .map(|it| format!("{:?} at {:?}", it.kind, it.range))
                        .collect::<Vec<_>>()
                };
                panic!(
                    "expected last usages {:?}, actual {:?}",
                    identities(&expected),
                    identities(&actual)
                );
            }
        });
    }
}

/// The distinct elements in their first order, like `mapToSet`/`toSet`.
fn distinct_elements<'a>(
    elements: impl Iterator<Item = &'a LivenessElement>,
) -> Vec<&'a LivenessElement> {
    let mut seen = BTreeSet::new();
    elements
        .filter(|it| seen.insert((it.range, it.kind)))
        .collect()
}

/// `"${cmt?.category?.javaClass?.simpleName}, ${cmt?.mutabilityCategory}"`.
fn render_cmt(cmt: Option<CmtInfo>) -> String {
    let category = cmt
        .and_then(|it| it.category)
        .map_or_else(|| "null".to_owned(), |it| format!("{it:?}"));
    let mutability_category = cmt.map_or_else(
        || "null".to_owned(),
        |it| format!("{:?}", it.mutability_category),
    );
    format!("{category}, {mutability_category}")
}

fn render_adjustment(adjustment: &AdjustmentInfo) -> String {
    let name = match adjustment.kind {
        AdjustmentKind::NeverToAny => "neverToAny",
        AdjustmentKind::Deref => "deref",
        AdjustmentKind::OverloadedDeref => "overloaded_deref",
        AdjustmentKind::OverloadedDerefMut => "overloaded_deref_mut",
        AdjustmentKind::BorrowReference | AdjustmentKind::BorrowPointer => "borrow",
        AdjustmentKind::MutToConstPointer => "mutToConstPtr",
        AdjustmentKind::Unsize => "unsize",
        AdjustmentKind::ClosureFnPointer => "closureFnPointer",
        AdjustmentKind::ReifyFnPointer => "reifyFnPointer",
        AdjustmentKind::UnsafeFnPointer => "unsafeFnPointer",
    };
    format!("{name}({})", adjustment.target)
}
