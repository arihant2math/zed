//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/RsMacroExpansionRangeMappingTest.kt

use rover_core::macros::{RsExpandedElementPsiElementExt, RsExpandedElementSyntaxTokenExt};
use rover_core::psi::attr_cache::AttrCache;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::RsReferenceElement;
use rover_syntax::generated::nodes::RsBinaryExpr;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

use crate::engine::resolve::element_at_marker;

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(runner, "RsMacroExpansionRangeMappingTest", [test_expression]);
}

fn test_expression(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        fixture.inline_main(
            "
        macro_rules! gen_foo {
            ($ e:expr) => { fn foo() { $ e; } };
        }
        gen_foo! {
            /*caret*/2 + 2
        }
        use self::foo;
                //^
    ",
        );
        let db = fixture.db();
        let marker = fixture.find_marker("^");
        assert!(marker.data.is_empty(), "Did not expect marker data");
        let reference = expect_hook(element_at_marker(
            db,
            fixture.file_id(),
            marker.offset,
            false,
            |it| it.is_reference_element(),
        ))
        .expect("no reference element at the marker");
        let resolved = reference
            .reference(db)
            .and_then(|it| it.resolve(db))
            .unwrap_or_else(|| panic!("Failed to resolve {}", reference.text(db)));
        let element_in_expansion = resolved
            .descendant_of_type_strict::<PsiNode<RsBinaryExpr>>(db)
            .expect("the function has a binary expression");
        assert!(
            element_in_expansion.is_expanded_from_macro(db),
            "Must resolve to macro expansion"
        );
        let element_in_call_body = element_in_expansion
            .find_element_expanded_from(db, true)
            .expect("Failed to find element expanded from");
        assert_eq!(
            fixture.caret_offset(),
            element_in_call_body.text_range().start()
        );

        // do reverse translation of offsets and check that they are equal to original
        let recovered_elements_in_expansion = element_in_call_body
            .find_expansion_elements(db, &AttrCache::NoCache)
            .expect("recoveredElementsInExpansion must not be null");
        let [recovered_element_in_expansion] = recovered_elements_in_expansion.as_slice() else {
            panic!("Expected list of 1 element, got: {recovered_elements_in_expansion:?}");
        };
        assert_eq!(
            element_in_expansion.text_range().start(),
            recovered_element_in_expansion.text_range().start()
        );
    });
}
