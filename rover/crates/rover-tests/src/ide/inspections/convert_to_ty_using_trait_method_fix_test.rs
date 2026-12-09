//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/inspections/typecheck/ConvertToTyUsingTraitMethodFixTestBase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/inspections/typecheck/ConvertToBorrowedTyWithMutFixTest.kt

use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

/// The arguments of a class extending `ConvertToTyUsingTraitMethodFixTestBase`.
struct TraitMethodFix {
    is_expected_mut: bool,
    trait_: &'static str,
    method: &'static str,
    imports: &'static str,
}

/// `ConvertToRefTyFixTest`, `ConvertToBorrowedTyWithMutFixTest`, `ConvertToMutTyFixTest` and
/// `ConvertToBorrowedTyFixTest`.
const SUBCLASSES: [TraitMethodFix; 4] = [
    TraitMethodFix {
        is_expected_mut: false,
        trait_: "AsRef",
        method: "as_ref",
        imports: "",
    },
    TraitMethodFix {
        is_expected_mut: true,
        trait_: "BorrowMut",
        method: "borrow_mut",
        imports: "use std::borrow::BorrowMut;",
    },
    TraitMethodFix {
        is_expected_mut: true,
        trait_: "AsMut",
        method: "as_mut",
        imports: "",
    },
    TraitMethodFix {
        is_expected_mut: false,
        trait_: "Borrow",
        method: "borrow",
        imports: "use std::borrow::Borrow;",
    },
];

impl TraitMethodFix {
    fn ref_(&self) -> &'static str {
        if self.is_expected_mut { "&mut " } else { "&" }
    }

    fn fix_name(&self) -> String {
        format!("Convert to {}A using `{}` trait", self.ref_(), self.trait_)
    }

    fn expand(&self, template: &str) -> String {
        template
            .replace("$imports", self.imports)
            .replace("$trait", self.trait_)
            .replace("$method", self.method)
            .replace("${ref}", self.ref_())
    }
}

fn test_trait_with_a_subs_is_impl_for_b(ctx: &MethodContext<'_>) {
    for fix in &SUBCLASSES {
        let before = fix.expand(
            "
        $imports

        struct A;
        struct B;

        impl $trait<A> for B { fn $method(&self) -> ${ref}A { ${ref}A } }

        fn main () {
            let a: ${ref}A = <error>B<caret></error>;
        }
    ",
        );
        let after = fix.expand(
            "
        $imports

        struct A;
        struct B;

        impl $trait<A> for B { fn $method(&self) -> ${ref}A { ${ref}A } }

        fn main () {
            let a: ${ref}A = B.$method();
        }
    ",
        );
        ctx.call_str("checkFixByText", &[&fix.fix_name(), &before, &after]);
    }
}

fn test_trait_with_c_subs_is_impl_for_b(ctx: &MethodContext<'_>) {
    for fix in &SUBCLASSES {
        let code = fix.expand(
            "
        $imports

        struct A;
        struct B;
        struct C;

        impl $trait<C> for B { fn $method(&self) -> ${ref}C { ${ref}C; } }

        fn main () {
            let a: ${ref}A = <error>B<caret></error>;
        }
    ",
        );
        ctx.call_str("checkFixIsUnavailable", &[&fix.fix_name(), &code]);
    }
}

fn test_trait_is_not_impl_for_b(ctx: &MethodContext<'_>) {
    for fix in &SUBCLASSES {
        let code = fix.expand(
            "
        struct A;
        struct B;

        fn main () {
            let a: ${ref}A = <error>B<caret></error>;
        }
    ",
        );
        ctx.call_str("checkFixIsUnavailable", &[&fix.fix_name(), &code]);
    }
}

const BORROW_MUT_IMPORTS: &str = "use std::borrow::BorrowMut;";

fn test_string_ref_to_mut_string(ctx: &MethodContext<'_>) {
    let code = "
        $imports

        fn main() {
            let mut s = String::from(\"hello\");

            change(<error>&s<caret></error>);
        }

        fn change(some_string: &mut String) {
            some_string.push_str(\", world\");
        }
    "
    .replace("$imports", BORROW_MUT_IMPORTS);
    ctx.call_str(
        "checkFixIsUnavailable",
        &["Convert to &mut String using `BorrowMut` trait", &code],
    );
}

fn test_string_to_mut_string(ctx: &MethodContext<'_>) {
    let code = "
        $imports

        fn main() {
            let s = String::from(\"hello\");

            change(<error>s<caret></error>);
        }

        fn change(some_string: &mut String) {
            some_string.push_str(\", world\");
        }
    "
    .replace("$imports", BORROW_MUT_IMPORTS);
    ctx.call_str(
        "checkFixIsUnavailable",
        &["Convert to &mut String using `BorrowMut` trait", &code],
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "ConvertToTyUsingTraitMethodFixTestBase",
        [
            test_trait_with_a_subs_is_impl_for_b,
            test_trait_with_c_subs_is_impl_for_b,
            test_trait_is_not_impl_for_b
        ]
    );
    runner.register_ported(
        "ConvertToBorrowedTyWithMutFixTest",
        "test &String to &mut String",
        test_string_ref_to_mut_string,
    );
    runner.register_ported(
        "ConvertToBorrowedTyWithMutFixTest",
        "test String to &mut String",
        test_string_to_mut_string,
    );
}
