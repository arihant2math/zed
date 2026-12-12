//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/RsChangeSignatureTest.kt

use std::collections::BTreeSet;
use std::panic::{self, AssertUnwindSafe};

use rover_base::text::TextRange;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsConstant, RsFunction, RsStructItem, RsTypeReference, RsValueParameter,
};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::RsRefactoringTestBase;
use rover_test_harness::hooks::HookError;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, MethodContext, Unsupported};
use rover_test_harness::util::panic_message;
use serde_json::{Value, json};

use crate::psi_util::find_element_in_editor;

/// The modifications of `RsChangeFunctionSignatureConfig` a test makes in the mocked change
/// signature dialog, as the edits of the `change_signature` refactoring.
struct SignatureEdits<'a> {
    fixture: &'a TestFixture,
    edits: Vec<Value>,
}

impl SignatureEdits<'_> {
    fn name(&mut self, name: &str) {
        self.edits.push(json!({ "name": name }));
    }

    fn return_type(&mut self, type_: impl Into<Value>) {
        self.edits.push(json!({ "returnType": type_.into() }));
    }

    /// `visibility = createVisibility(vis)`, `""` for `visibility = null`.
    fn visibility(&mut self, visibility: &str) {
        self.edits.push(json!({ "visibility": visibility }));
    }

    fn is_async(&mut self, is_async: bool) {
        self.edits.push(json!({ "isAsync": is_async }));
    }

    fn is_unsafe(&mut self, is_unsafe: bool) {
        self.edits.push(json!({ "isUnsafe": is_unsafe }));
    }

    /// `parameters.add(index, parameter)`, at the end without `index`.
    fn add(&mut self, index: Option<usize>, parameter: Value) {
        match index {
            Some(index) => self.edits.push(json!({ "add": parameter, "index": index })),
            None => self.edits.push(json!({ "add": parameter })),
        }
    }

    /// `parameters[index] = parameter`.
    fn set(&mut self, index: usize, parameter: Value) {
        self.edits.push(json!({ "set": parameter, "index": index }));
    }

    fn remove_at(&mut self, index: usize) {
        self.edits.push(json!({ "removeAt": index }));
    }

    fn remove_last(&mut self) {
        self.edits.push(json!({ "removeLast": true }));
    }

    fn clear(&mut self) {
        self.edits.push(json!({ "clear": true }));
    }

    /// `swapParameters(a, b)`.
    fn swap(&mut self, a: usize, b: usize) {
        self.edits.push(json!({ "swap": [a, b] }));
    }

    /// `parameters[to] = parameters[from]`.
    fn copy(&mut self, from: usize, to: usize) {
        self.edits.push(json!({ "copy": from, "index": to }));
    }

    /// `parameters[index].patText = pattern`.
    fn set_pattern(&mut self, index: usize, pattern: &str) {
        self.edits
            .push(json!({ "pattern": pattern, "index": index }));
    }

    /// `parameters[index].type = type`.
    fn set_type(&mut self, index: usize, type_: impl Into<Value>) {
        self.edits
            .push(json!({ "type": type_.into(), "index": index }));
    }

    /// `findElementInEditor<RsValueParameter>().typeReference`.
    fn value_parameter_type(&self) -> Value {
        let db = self.fixture.db();
        let type_reference = find_element_in_editor::<RsValueParameter>(self.fixture)
            .type_reference(db)
            .expect("the parameter has a type");
        json!({ "at": range(type_reference.text_range()) })
    }

    /// `findElementInEditor<RsTypeReference>()`.
    fn type_reference(&self) -> Value {
        let type_reference = find_element_in_editor::<RsTypeReference>(self.fixture);
        json!({ "at": range(type_reference.text_range()) })
    }

    /// `referToType(text, findElementInEditor<T>())`.
    fn refer_to_type<T: AstNode>(&self, text: &str) -> Value {
        json!({ "text": text, "context": self.marked_element_range::<T>() })
    }

    /// `createExprWithContext(text, findElementInEditor<T>())`.
    fn expr_with_context<T: AstNode>(&self, text: &str) -> Value {
        json!({ "text": text, "context": self.marked_element_range::<T>() })
    }

    fn marked_element_range<T: AstNode>(&self) -> Value {
        let element = find_element_in_editor::<T>(self.fixture);
        range(element.text_range())
    }
}

fn range(range: TextRange) -> Value {
    json!([u32::from(range.start()), u32::from(range.end())])
}

/// `createExprWithContext(text, function)`.
fn expr_with_function_context(text: &str) -> Value {
    json!({ "text": text, "context": "function" })
}

/// `parameter(patText, type, defaultValue)`: `createType` for a string type, `createExpr` for a
/// string default value.
fn param(pattern: &str, type_: impl Into<Value>, default_value: Option<Value>) -> Value {
    json!({
        "pattern": pattern,
        "type": type_.into(),
        "defaultValue": default_value.unwrap_or_else(|| json!("")),
    })
}

/// `doTest(code, expected) { modifyConfig }`.
#[track_caller]
fn do_test(
    ctx: &MethodContext<'_>,
    code: &str,
    expected: &str,
    modify_config: impl Fn(&mut SignatureEdits<'_>),
) {
    RsRefactoringTestBase::new("change_signature", Value::Null)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_test_with_options(code, expected, |fixture| {
            let mut edits = SignatureEdits {
                fixture,
                edits: Vec::new(),
            };
            modify_config(&mut edits);
            json!({ "edits": edits.edits })
        });
}

/// `checkConflicts(code, expectedConflicts) { modifyConfig }`: the refactoring leaves `code`
/// unchanged and shows exactly `expected_conflicts`.
#[track_caller]
fn check_conflicts(
    ctx: &MethodContext<'_>,
    code: &str,
    expected_conflicts: &[&str],
    modify_config: impl Fn(&mut SignatureEdits<'_>),
) {
    let expected: BTreeSet<String> = expected_conflicts
        .iter()
        .map(|it| (*it).to_owned())
        .collect();
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        do_test(ctx, code, code, &modify_config)
    }));
    match result {
        Ok(()) => assert!(
            expected.is_empty(),
            "No conflicts found, expected {expected:?}"
        ),
        Err(payload) if payload.is::<HookError>() => panic::resume_unwind(payload),
        Err(payload) => {
            let conflicts: BTreeSet<String> = panic_message(payload.as_ref())
                .lines()
                .map(str::to_owned)
                .collect();
            assert_eq!(expected, conflicts);
        }
    }
}

fn test_available_if_a_parameter_is_cfg_enabled(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(#[cfg(intellij_rust)] a: u32) {}
    "#,
        r#"
        fn bar(#[cfg(intellij_rust)] a: u32) {}
    "#,
        |c| {
            c.name("bar");
        },
    );
}

fn test_do_not_change_anything(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        async unsafe fn foo/*caret*/(a: u32, b: bool) -> u32 { 0 }
        fn bar() {
            unsafe { foo(1, true); }
        }
    "#,
        r#"
        async unsafe fn foo(a: u32, b: bool) -> u32 { 0 }
        fn bar() {
            unsafe { foo(1, true); }
        }
    "#,
        |_| {},
    );
}

fn test_do_not_change_anything_2(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod inner {
            pub struct Struct {}
        }

        fn func/*caret*/(a: inner::Struct) {}
    "#,
        r#"
        mod inner {
            pub struct Struct {}
        }

        fn func(a: inner::Struct) {}
    "#,
        |_| {},
    );
}

fn test_rename_function_reference(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/() {}
        fn id<T>(t: T) {}

        fn baz() {
            id(foo)
        }
    "#,
        r#"
        fn bar/*caret*/() {}
        fn id<T>(t: T) {}

        fn baz() {
            id(bar)
        }
    "#,
        |c| {
            c.name("bar");
        },
    );
}

fn test_rename_function_import(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod bar {
            pub fn foo/*caret*/() {}
        }
        use bar::{foo};
    "#,
        r#"
        mod bar {
            pub fn baz/*caret*/() {}
        }
        use bar::{baz};
    "#,
        |c| {
            c.name("baz");
        },
    );
}

fn test_rename_function(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/() {}
    "#,
        r#"
        fn bar() {}
    "#,
        |c| {
            c.name("bar");
        },
    );
}

fn test_rename_function_change_usage(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/() {}
        fn test() {
            foo()
        }
    "#,
        r#"
        fn bar() {}
        fn test() {
            bar()
        }
    "#,
        |c| {
            c.name("bar");
        },
    );
}

fn test_rename_function_change_complex_path_usage(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod inner {
            pub fn foo/*caret*/() {}
        }
        fn test() {
            inner::foo()
        }
    "#,
        r#"
        mod inner {
            pub fn bar() {}
        }
        fn test() {
            inner::bar()
        }
    "#,
        |c| {
            c.name("bar");
        },
    );
}

fn test_rename_method_change_usage(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self) {}
        }

        fn test(s: S) {
            s.foo();
        }
    "#,
        r#"
        struct S;
        impl S {
            fn bar(&self) {}
        }

        fn test(s: S) {
            s.bar();
        }
    "#,
        |c| {
            c.name("bar");
        },
    );
}

fn test_change_visibility(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        pub fn foo/*caret*/() {}
    "#,
        r#"
        pub(crate) fn foo() {}
    "#,
        |c| {
            c.visibility("pub(crate)");
        },
    );
}

fn test_remove_visibility(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        pub fn foo/*caret*/() {}
    "#,
        r#"
        fn foo() {}
    "#,
        |c| {
            c.visibility("");
        },
    );
}

fn test_add_visibility_with_attribute(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        #[attr]
        fn foo/*caret*/() {}
    "#,
        r#"
        #[attr]
        pub fn foo() {}
    "#,
        |c| {
            c.visibility("pub");
        },
    );
}

fn test_add_visibility_with_comment(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        // comment
        fn foo/*caret*/() {}
    "#,
        r#"
        // comment
        pub fn foo() {}
    "#,
        |c| {
            c.visibility("pub");
        },
    );
}

fn test_add_visibility_with_attribute_and_comment(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        // comment
        #[attr]
        fn foo/*caret*/() {}
    "#,
        r#"
        // comment
        #[attr]
        pub fn foo() {}
    "#,
        |c| {
            c.visibility("pub");
        },
    );
}

fn test_change_return_type(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/() -> i32 { 0 }
    "#,
        r#"
        fn foo() -> u32 { 0 }
    "#,
        |c| {
            c.return_type("u32");
        },
    );
}

fn test_change_return_type_lifetime(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo<'a, 'b>/*caret*/(a: &'a u32, b: &'b u32) -> &'a i32 { 0 }
    "#,
        r#"
        fn foo<'a, 'b>(a: &'a u32, b: &'b u32) -> &'b i32 { 0 }
    "#,
        |c| {
            c.return_type("&'b i32");
        },
    );
}

fn test_add_return_type(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/() {}
    "#,
        r#"
        fn foo() -> u32 {}
    "#,
        |c| {
            c.return_type("u32");
        },
    );
}

fn test_add_return_type_with_lifetime(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/<'a>(a: &'a u32) { a }
                          //^
    "#,
        r#"
        fn foo/*caret*/<'a>(a: &'a u32) -> &'a u32 { a }
                          //^
    "#,
        |c| {
            c.return_type("&'a u32");
        },
    );
}

fn test_add_return_type_with_default_type_arguments(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        struct S<T, R=u32>(T, R);
        fn foo/*caret*/(s: S<bool>) { unimplemented!() }
                      //^
    "#,
        r#"
        struct S<T, R=u32>(T, R);
        fn foo/*caret*/(s: S<bool>) -> S<bool> { unimplemented!() }
                      //^
    "#,
        |c| {
            let parameter = c.value_parameter_type();
            c.return_type(parameter);
        },
    );
}

fn test_remove_return_type(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/() -> u32 { 0 }
    "#,
        r#"
        fn foo() { 0 }
    "#,
        |c| {
            c.return_type("()");
        },
    );
}

fn test_remove_return_type_without_block(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        trait Trait {
            fn foo/*caret*/() -> i32;
        }
    "#,
        r#"
        trait Trait {
            fn foo() -> u32;
        }
    "#,
        |c| {
            c.return_type("u32");
        },
    );
}

fn test_remove_only_parameter(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32) {
            let c = a;
        }
        fn bar() {
            foo(0);
        }
    "#,
        r#"
        fn foo() {
            let c = a;
        }
        fn bar() {
            foo();
        }
    "#,
        |c| {
            c.remove_at(0);
        },
    );
}

fn test_remove_first_parameter(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32, b: u32) {
            let c = a;
        }
        fn bar() {
            foo(0, 1);
        }
    "#,
        r#"
        fn foo(b: u32) {
            let c = a;
        }
        fn bar() {
            foo(1);
        }
    "#,
        |c| {
            c.remove_at(0);
        },
    );
}

fn test_remove_middle_parameter(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32, b: u32, c: u32) {
            let c = a;
        }
        fn bar() {
            foo(0, 1, 2);
        }
    "#,
        r#"
        fn foo(a: u32, c: u32) {
            let c = a;
        }
        fn bar() {
            foo(0, 2);
        }
    "#,
        |c| {
            c.remove_at(1);
        },
    );
}

fn test_remove_last_parameter(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32, b: u32) {}
        fn bar() {
            foo(0, 1);
        }
    "#,
        r#"
        fn foo(a: u32) {}
        fn bar() {
            foo(0);
        }
    "#,
        |c| {
            c.remove_last();
        },
    );
}

fn test_remove_last_parameter_multiline(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(
            a: u32,
            b: u32,
        ) {}
        fn bar() {
            foo(
                0,
                1
            );
        }
    "#,
        r#"
        fn foo(a: u32) {}
        fn bar() {
            foo(0);
        }
    "#,
        |c| {
            c.remove_last();
        },
    );
}

fn test_remove_last_method_parameter_multiline(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(
                &self,
                a: u32,
            ) {}
        }
        fn bar(s: S) {
            s.foo(
                0,
            );
        }
    "#,
        r#"
        struct S;
        impl S {
            fn foo(&self) {}
        }
        fn bar(s: S) {
            s.foo();
        }
    "#,
        |c| {
            c.remove_last();
        },
    );
}

fn test_remove_parameter_trailing_comma(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32, b: u32,) {}
    "#,
        r#"
        fn foo(a: u32) {}
    "#,
        |c| {
            c.remove_last();
        },
    );
}

fn test_remove_method_parameter_trailing_comma(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self, a: u32, b: u32,) {}
        }
    "#,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self, a: u32) {}
        }
    "#,
        |c| {
            c.remove_last();
        },
    );
}

fn test_remove_last_parameter_trailing_comma(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32,) {}
    "#,
        r#"
        fn foo() {}
    "#,
        |c| {
            c.clear();
        },
    );
}

fn test_remove_last_method_parameter_trailing_comma(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self, a: u32,) {}
        }
    "#,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self) {}
        }
    "#,
        |c| {
            c.clear();
        },
    );
}

fn test_add_only_parameter(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/() {}
        fn bar() {
            foo();
        }
    "#,
        r#"
        fn foo(a: u32) {}
        fn bar() {
            foo();
        }
    "#,
        |c| {
            c.add(None, param("a", "u32", None));
        },
    );
}

fn test_add_last_parameter(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32) {}
        fn bar() {
            foo(0);
        }
    "#,
        r#"
        fn foo(a: u32, b: u32) {}
        fn bar() {
            foo(0, );
        }
    "#,
        |c| {
            c.add(None, param("b", "u32", None));
        },
    );
}

fn test_add_parameter_in_the_middle_multiline(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(
            a: u32,
            c: u32,
        ) {}
        fn bar() {
            foo(
                0,
                1,
            );
        }
    "#,
        r#"
        fn foo(
            a: u32,
            b: u32,
            c: u32,
        ) {}
        fn bar() {
            foo(
                0,
                ,
                1,
            );
        }
    "#,
        |c| {
            c.add(Some(1), param("b", "u32", None));
        },
    );
}

fn test_add_multiple_parameters(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32) {}
        fn bar() {
            foo(0);
        }
    "#,
        r#"
        fn foo(a: u32, b: u32, c: u32) {}
        fn bar() {
            foo(0, , );
        }
    "#,
        |c| {
            c.add(None, param("b", "u32", None));
            c.add(None, param("c", "u32", None));
        },
    );
}

fn test_add_parameter_with_lifetime(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/<'a>(a: &'a u32) {}
                          //^
    "#,
        r#"
        fn foo/*caret*/<'a>(a: &'a u32, b: &'a u32) {}
                          //^
    "#,
        |c| {
            let parameter = c.value_parameter_type();
            c.add(None, param("b", parameter, None));
        },
    );
}

fn test_add_parameter_with_default_type_arguments(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        struct S<T, R=u32>(T, R);
        fn foo/*caret*/(a: S<bool>) { unimplemented!() }
                      //^
    "#,
        r#"
        struct S<T, R=u32>(T, R);
        fn foo/*caret*/(a: S<bool>, b: S<bool>) { unimplemented!() }
                      //^
    "#,
        |c| {
            let parameter = c.value_parameter_type();
            c.add(None, param("b", parameter, None));
        },
    );
}

fn test_add_parameter_to_method(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self) {}
        }
        fn bar(s: S) {
            s.foo();
        }
    "#,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self, a: u32) {}
        }
        fn bar(s: S) {
            s.foo();
        }
    "#,
        |c| {
            c.add(None, param("a", "u32", None));
        },
    );
}

fn test_add_only_parameter_with_default_value(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/() {}
        fn bar() {
            foo();
        }
    "#,
        r#"
        fn foo(a: u32) {}
        fn bar() {
            foo(10);
        }
    "#,
        |c| {
            c.add(None, param("a", "u32", Some(json!("10"))));
        },
    );
}

fn test_add_last_parameter_with_default_value(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32) {}
        fn bar() {
            foo(0);
        }
    "#,
        r#"
        fn foo(a: u32, b: u32) {}
        fn bar() {
            foo(0, 10);
        }
    "#,
        |c| {
            c.add(None, param("b", "u32", Some(json!("10"))));
        },
    );
}

fn test_import_default_value_type(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod foo {
            pub struct S(u32);
            pub fn bar/*caret*/(a: u32) {}
                 //^
        }

        fn baz() {
            foo::bar(0);
        }
    "#,
        r#"
        use crate::foo::S;

        mod foo {
            pub struct S(u32);
            pub fn bar(a: u32, b: S) {}
                 //^
        }

        fn baz() {
            foo::bar(0, S(1));
        }
    "#,
        |c| {
            c.add(
                None,
                param("b", "S", Some(expr_with_function_context("S(1)"))),
            );
        },
    );
}

fn test_don_t_import_default_value_type_from_current_module(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod foo {
            pub fn bar/*caret*/() {}
        }

        const S: i32 = 0;
            //^
        fn baz() {
            foo::bar();
        }
    "#,
        r#"
        mod foo {
            pub fn bar(a: i32) {}
        }

        const S: i32 = 0;
            //^
        fn baz() {
            foo::bar(S);
        }
    "#,
        |c| {
            let default_value = c.expr_with_context::<RsConstant>("S");
            c.add(None, param("a", "i32", Some(default_value)));
        },
    );
}

fn test_import_default_value_type_inside_path(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod foo {
            pub enum Option<T> {
                Some(T),
                None
            }

            pub struct S1<T>(pub Option<T>);
            pub struct S2;
            pub fn bar/*caret*/(a: u32) {}
                 //^
        }

        fn baz() {
            foo::bar(0);
        }
    "#,
        r#"
        use crate::foo::{Option, S1, S2};

        mod foo {
            pub enum Option<T> {
                Some(T),
                None
            }

            pub struct S1<T>(pub Option<T>);
            pub struct S2;
            pub fn bar/*caret*/(a: u32, b: S1<S2>) {}
                 //^
        }

        fn baz() {
            foo::bar(0, S1::<S2>(Option::None));
        }
    "#,
        |c| {
            c.add(
                None,
                param(
                    "b",
                    "S1<S2>",
                    Some(expr_with_function_context("S1::<S2>(Option::None)")),
                ),
            );
        },
    );
}

fn test_swap_parameters(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32, b: u32) {}
        fn bar() {
            foo(0, 1);
        }
    "#,
        r#"
        fn foo(b: u32, a: u32) {}
        fn bar() {
            foo(1, 0);
        }
    "#,
        |c| {
            c.swap(0, 1);
        },
    );
}

fn test_swap_method_parameters(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self, a: u32, b: u32) {}
        }
        fn bar(s: S) {
            s.foo(0, 1);
        }
    "#,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self, b: u32, a: u32) {}
        }
        fn bar(s: S) {
            s.foo(1, 0);
        }
    "#,
        |c| {
            c.swap(0, 1);
        },
    );
}

fn test_remove_only_method_parameter(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self, a: u32) {}
        }
        fn bar(s: S) {
            S::foo(&s, 0);
        }
    "#,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self) {}
        }
        fn bar(s: S) {
            S::foo(&s);
        }
    "#,
        |c| {
            c.clear();
        },
    );
}

fn test_swap_method_parameters_ufcs(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self, a: u32, b: u32) {}
        }
        fn bar(s: S) {
            S::foo(&s, 0, 1);
        }
    "#,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self, b: u32, a: u32) {}
        }
        fn bar(s: S) {
            S::foo(&s, 1, 0);
        }
    "#,
        |c| {
            c.swap(0, 1);
        },
    );
}

fn test_add_method_parameter_ufcs(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self) {}
        }
        fn bar(s: S) {
            S::foo(&s);
        }
    "#,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self, a: u32) {}
        }
        fn bar(s: S) {
            S::foo(&s, );
        }
    "#,
        |c| {
            c.add(None, param("a", "u32", None));
        },
    );
}

fn test_delete_method_parameter_ufcs(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self, a: u32, b: u32) {}
        }
        fn bar(s: S) {
            S::foo(&s, 0, 1);
        }
    "#,
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self, b: u32) {}
        }
        fn bar(s: S) {
            S::foo(&s, 1);
        }
    "#,
        |c| {
            c.remove_at(0);
        },
    );
}

fn test_swap_parameters_with_comments(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/( /*a0*/ a /*a1*/ : u32 /*a2*/ , /*b0*/ b: u32 /*b1*/ ) {}
        fn bar() {
            foo(0, 1);
        }
    "#,
        r#"
        fn foo(/*b0*/ b: u32 /*b1*/, /*a0*/ a /*a1*/ : u32 /*a2*/) {}
        fn bar() {
            foo(1, 0);
        }
    "#,
        |c| {
            c.swap(0, 1);
        },
    );
}

fn test_swap_arguments_with_comments(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32, b: u32) {}
        fn bar() {
            foo( /*a0*/ 0 /*a1*/  /*a2*/ , /*b0*/ 1 /*b1*/ );
        }
    "#,
        r#"
        fn foo(b: u32, a: u32) {}
        fn bar() {
            foo(/*b0*/ 1 /*b1*/, /*a0*/ 0 /*a1*/  /*a2*/);
        }
    "#,
        |c| {
            c.swap(0, 1);
        },
    );
}

fn test_multiple_move(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32, b: u32, c: u32) {}
        fn bar() {
            foo(0, 1, 2);
        }
    "#,
        r#"
        fn foo(b: u32, c: u32, a: u32) {}
        fn bar() {
            foo(1, 2, 0);
        }
    "#,
        |c| {
            c.swap(0, 1);
            c.swap(1, 2);
        },
    );
}

fn test_swap_back(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32, b: u32, c: u32) {}
        fn bar() {
            foo(0, 1, 2);
        }
    "#,
        r#"
        fn foo(a: u32, b: u32, c: u32) {}
        fn bar() {
            foo(0, 1, 2);
        }
    "#,
        |c| {
            c.swap(0, 1);
            c.swap(1, 0);
        },
    );
}

fn test_move_and_add_parameter(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32, b: u32) {}
        fn bar() {
            foo(0, 1);
        }
    "#,
        r#"
        fn foo(b: u32, a: u32) {}
        fn bar() {
            foo(1, );
        }
    "#,
        |c| {
            c.copy(1, 0);
            c.set(1, param("a", "u32", None));
        },
    );
}

fn test_rename_parameter_ident_with_ident(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32) {
            let _ = a;
            let _ = a + 1;
        }
    "#,
        r#"
        fn foo(b: u32) {
            let _ = b;
            let _ = b + 1;
        }
    "#,
        |c| {
            c.set_pattern(0, "b");
        },
    );
}

fn test_rename_parameter_complex_pat_with_ident(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/((a, b): (u32, u32)) {
            let _ = a;
        }
    "#,
        r#"
        fn foo(x: (u32, u32)) {
            let _ = a;
        }
    "#,
        |c| {
            c.set_pattern(0, "x");
        },
    );
}

fn test_rename_parameter_ident_with_complex_pat(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: (u32, u32)) {
            let _ = a;
        }
    "#,
        r#"
        fn foo((x, y): (u32, u32)) {
            let _ = a;
        }
    "#,
        |c| {
            c.set_pattern(0, "(x, y)");
        },
    );
}

fn test_change_parameter_type(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32) {}
    "#,
        r#"
        fn foo(a: i32) {}
    "#,
        |c| {
            c.set_type(0, "i32");
        },
    );
}

fn test_wrong_argument_count(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32) {}
        fn bar() {
            foo(1, 2, 3)
        }
    "#,
        r#"
        fn foo() {}
        fn bar() {
            foo(1, 2, 3)
        }
    "#,
        |c| {
            c.clear();
        },
    );
}

fn test_add_async(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32) {}
    "#,
        r#"
        async fn foo(a: u32) {}
    "#,
        |c| {
            c.is_async(true);
        },
    );
}

fn test_remove_async(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        async fn foo/*caret*/(a: u32) {}
    "#,
        r#"
        fn foo(a: u32) {}
    "#,
        |c| {
            c.is_async(false);
        },
    );
}

fn test_add_unsafe(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32) {}
    "#,
        r#"
        unsafe fn foo(a: u32) {}
    "#,
        |c| {
            c.is_unsafe(true);
        },
    );
}

fn test_remove_unsafe(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        unsafe fn foo/*caret*/(a: u32) {}
    "#,
        r#"
        fn foo(a: u32) {}
    "#,
        |c| {
            c.is_unsafe(false);
        },
    );
}

fn test_add_async_unsafe_and_visibility(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32) {}
    "#,
        r#"
        pub async unsafe fn foo(a: u32) {}
    "#,
        |c| {
            c.is_async(true);
            c.is_unsafe(true);
            c.visibility("pub");
        },
    );
}

fn test_import_return_type_in_different_module(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod foo {
            pub struct S;
                     //^
        }
        mod bar {
            fn baz/*caret*/() {}
        }
    "#,
        r#"
        mod foo {
            pub struct S;
                     //^
        }
        mod bar {
            use crate::foo::S;

            fn baz/*caret*/() -> S {}
        }
    "#,
        |c| {
            let type_ = c.refer_to_type::<RsStructItem>("S");
            c.return_type(type_);
        },
    );
}

fn test_don_t_import_return_type_when_used_absolute_path(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod foo {
            pub struct S;
        }
        mod bar {
            fn func/*caret*/() {}
        }    //^
    "#,
        r#"
        mod foo {
            pub struct S;
        }
        mod bar {
            fn func/*caret*/() -> crate::foo::S {}
        }    //^
    "#,
        |c| {
            let type_ = c.refer_to_type::<RsFunction>("crate::foo::S");
            c.return_type(type_);
        },
    );
}

fn test_import_new_parameter_type_in_different_module(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod foo {
            pub struct S;
                     //^
        }
        mod bar {
            fn baz/*caret*/() {}
        }
    "#,
        r#"
        mod foo {
            pub struct S;
                     //^
        }
        mod bar {
            use crate::foo::S;

            fn baz/*caret*/(s: S) {}
        }
    "#,
        |c| {
            let type_ = c.refer_to_type::<RsStructItem>("S");
            c.add(None, param("s", type_, None));
        },
    );
}

fn test_import_changed_parameter_type_in_different_module(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod foo {
            pub struct S;
                     //^
        }
        mod bar {
            fn baz/*caret*/(s: u32) {}
        }
    "#,
        r#"
        mod foo {
            pub struct S;
                     //^
        }
        mod bar {
            use crate::foo::S;

            fn baz/*caret*/(s: S) {}
        }
    "#,
        |c| {
            let type_ = c.refer_to_type::<RsStructItem>("S");
            c.set_type(0, type_);
        },
    );
}

fn test_name_conflict_module(ctx: &MethodContext<'_>) {
    check_conflicts(
        ctx,
        r#"
        fn foo/*caret*/() {}
        fn bar() {}
    "#,
        &[r#"The name bar conflicts with an existing item in main.rs (in test_package)"#],
        |c| {
            c.name("bar");
        },
    );
}

fn test_name_conflict_impl(ctx: &MethodContext<'_>) {
    check_conflicts(
        ctx,
        r#"
        struct S;

        impl S {
            fn foo/*caret*/() {}
            fn bar() {}
        }
    "#,
        &[r#"The name bar conflicts with an existing item in impl S (in test_package)"#],
        |c| {
            c.name("bar");
        },
    );
}

fn test_name_conflict_trait(ctx: &MethodContext<'_>) {
    check_conflicts(
        ctx,
        r#"
        struct S;
        trait Trait {
            fn foo/*caret*/();
            fn bar();
        }
    "#,
        &[r#"The name bar conflicts with an existing item in Trait (in test_package)"#],
        |c| {
            c.name("bar");
        },
    );
}

fn test_name_conflict_extern(ctx: &MethodContext<'_>) {
    check_conflicts(
        ctx,
        r#"
        extern "C" {
            fn foo/*caret*/();
            fn bar();
        }
    "#,
        &[r#"The name bar conflicts with an existing item in main.rs (in test_package)"#],
        |c| {
            c.name("bar");
        },
    );
}

fn test_visibility_conflict_function_call(ctx: &MethodContext<'_>) {
    check_conflicts(
        ctx,
        r#"
        mod foo {
            pub fn bar/*caret*/() {}
        }
        fn baz() {
            foo::bar();
        }
    "#,
        &[r#"The function will not be visible from test_package after the refactoring"#],
        |c| {
            c.visibility("");
        },
    );
}

fn test_visibility_conflict_method_call(ctx: &MethodContext<'_>) {
    check_conflicts(
        ctx,
        r#"
        mod foo {
            pub struct S;
            impl S {
                pub fn bar/*caret*/(&self) {}
            }
        }
        mod foo2 {
            fn baz(s: super::foo::S) {
                s.bar();
            }
        }
    "#,
        &[r#"The function will not be visible from test_package::foo2 after the refactoring"#],
        |c| {
            c.visibility("");
        },
    );
}

fn test_no_visibility_conflict_module(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod foo {}
        fn foo/*caret*/() {}
    "#,
        r#"
        mod foo {}
        fn foo/*caret*/() {}
    "#,
        |_| {},
    );
}

fn test_no_visibility_conflict_disabled_function(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn bar/*caret*/() {}

        #[cfg(not(intellij_rust))]
        fn foo() {}
    "#,
        r#"
        fn foo/*caret*/() {}

        #[cfg(not(intellij_rust))]
        fn foo() {}
    "#,
        |c| {
            c.name("foo");
        },
    );
}

fn test_no_visibility_conflict_restricted_mod(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod foo2 {
            mod foo {
                fn bar/*caret*/() {}
            }
            fn baz() {
                foo::bar();
            }
        }

    "#,
        r#"
        mod foo2 {
            mod foo {
                pub(in super) fn bar/*caret*/() {}
            }
            fn baz() {
                foo::bar();
            }
        }

    "#,
        |c| {
            c.visibility("pub(in super)");
        },
    );
}

fn test_change_overridden_methods_and_usages_when_invoked_on_trait(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        trait Trait {
            fn foo/*caret*/(&self);
        }

        struct S;
        impl Trait for S {
            fn foo(&self) {}
        }

        fn bar1(t: &dyn Trait) {
            t.foo();
        }
        fn bar2(s: S) {
            s.foo();
        }
        fn bar3<T: Trait>(t: &T) {
            t.foo();
        }
    "#,
        r#"
        trait Trait {
            fn bar(&self) -> u32;
        }

        struct S;
        impl Trait for S {
            fn bar(&self) -> u32 {}
        }

        fn bar1(t: &dyn Trait) {
            t.bar();
        }
        fn bar2(s: S) {
            s.bar();
        }
        fn bar3<T: Trait>(t: &T) {
            t.bar();
        }
    "#,
        |c| {
            c.name("bar");
            c.return_type("u32");
        },
    );
}

fn test_change_overridden_methods_and_usages_when_invoked_on_impl(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        trait Trait {
            fn foo(&self);
        }

        struct S;
        impl Trait for S {
            fn foo/*caret*/(&self) {}
        }

        fn bar1(t: &dyn Trait) {
            t.foo();
        }
        fn bar2(s: S) {
            s.foo();
        }
        fn bar3<T: Trait>(t: &T) {
            t.foo();
        }
    "#,
        r#"
        trait Trait {
            fn bar(&self) -> u32;
        }

        struct S;
        impl Trait for S {
            fn bar(&self) -> u32 {}
        }

        fn bar1(t: &dyn Trait) {
            t.bar();
        }
        fn bar2(s: S) {
            s.bar();
        }
        fn bar3<T: Trait>(t: &T) {
            t.bar();
        }
    "#,
        |c| {
            c.name("bar");
            c.return_type("u32");
        },
    );
}

fn test_change_called_function(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo() {}
        fn baz() {
            foo/*caret*/();
        }
    "#,
        r#"
        fn foo2() {}
        fn baz() {
            foo2();
        }
    "#,
        |c| {
            c.name("foo2");
        },
    );
}

fn test_change_nested_called_function(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo() -> u32 { 0 }
        fn bar(a: u32) {}
        fn baz() {
            bar(foo(/*caret*/));
        }
    "#,
        r#"
        fn foo2() -> u32 { 0 }
        fn bar(a: u32) {}
        fn baz() {
            bar(foo2());
        }
    "#,
        |c| {
            c.name("foo2");
        },
    );
}

fn test_change_called_method(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        struct S;
        impl S {
            fn foo(&self) {}
        }
        fn baz(s: S) {
            s.foo/*caret*/();
        }
    "#,
        r#"
        struct S;
        impl S {
            fn foo2(&self) {}
        }
        fn baz(s: S) {
            s.foo2();
        }
    "#,
        |c| {
            c.name("foo2");
        },
    );
}

fn test_do_not_import_default_type_arguments(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod foo {
            pub struct S;
            pub struct Vec<T = S>(T);

            fn bar(t: Vec) {}
                      //^
        }

        fn bar/*caret*/() {}
    "#,
        r#"
        use crate::foo::Vec;

        mod foo {
            pub struct S;
            pub struct Vec<T = S>(T);

            fn bar(t: Vec) {}
                      //^
        }

        fn bar/*caret*/(a: Vec) -> Vec {}
    "#,
        |c| {
            let vec = c.type_reference();
            c.add(None, param("a", vec.clone(), None));
            c.return_type(vec);
        },
    );
}

fn test_import_aliased_type(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        mod foo {
            pub struct S;
            pub type Foo = S;

            fn bar(t: Foo) {}
                      //^
        }

        fn bar/*caret*/() {}
    "#,
        r#"
        use crate::foo::Foo;

        mod foo {
            pub struct S;
            pub type Foo = S;

            fn bar(t: Foo) {}
                      //^
        }

        fn bar(a: Foo) -> Foo {}
    "#,
        |c| {
            let foo_ty = c.type_reference();
            c.add(None, param("a", foo_ty.clone(), None));
            c.return_type(foo_ty);
        },
    );
}

fn test_add_self_parameter_to_function(ctx: &MethodContext<'_>) {
    do_test(
        ctx,
        r#"
        fn foo/*caret*/(a: u32) {}

        fn bar() {
            foo(1);
        }
    "#,
        r#"
        fn foo(a: u32, ) {}

        fn bar() {
            foo(1, );
        }
    "#,
        |c| {
            c.add(None, param("self", "u32", None));
        },
    );
}

/// `checkError(code, errorMessage)`: the change signature action fails with `error_message`
/// before the dialog is shown.
fn check_error(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let error_message = ctx.call.string(1)?;
    RsRefactoringTestBase::new("change_signature", json!({ "edits": [] }))
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check_error(ctx.call.string(0)?, |message| {
            assert_eq!(error_message, message)
        });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsChangeSignatureTest", "checkError", check_error);
    runner.register_ported(
        "RsChangeSignatureTest",
        "test available if a parameter is cfg-enabled",
        test_available_if_a_parameter_is_cfg_enabled,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test do not change anything",
        test_do_not_change_anything,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test do not change anything 2",
        test_do_not_change_anything_2,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test rename function reference",
        test_rename_function_reference,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test rename function import",
        test_rename_function_import,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test rename function",
        test_rename_function,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test rename function change usage",
        test_rename_function_change_usage,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test rename function change complex path usage",
        test_rename_function_change_complex_path_usage,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test rename method change usage",
        test_rename_method_change_usage,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test change visibility",
        test_change_visibility,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove visibility",
        test_remove_visibility,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add visibility with attribute",
        test_add_visibility_with_attribute,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add visibility with comment",
        test_add_visibility_with_comment,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add visibility with attribute and comment",
        test_add_visibility_with_attribute_and_comment,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test change return type",
        test_change_return_type,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test change return type lifetime",
        test_change_return_type_lifetime,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add return type",
        test_add_return_type,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add return type with lifetime",
        test_add_return_type_with_lifetime,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add return type with default type arguments",
        test_add_return_type_with_default_type_arguments,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove return type",
        test_remove_return_type,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove return type without block",
        test_remove_return_type_without_block,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove only parameter",
        test_remove_only_parameter,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove first parameter",
        test_remove_first_parameter,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove middle parameter",
        test_remove_middle_parameter,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove last parameter",
        test_remove_last_parameter,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove last parameter (multiline)",
        test_remove_last_parameter_multiline,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove last method parameter (multiline)",
        test_remove_last_method_parameter_multiline,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove parameter trailing comma",
        test_remove_parameter_trailing_comma,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove method parameter trailing comma",
        test_remove_method_parameter_trailing_comma,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove last parameter trailing comma",
        test_remove_last_parameter_trailing_comma,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove last method parameter trailing comma",
        test_remove_last_method_parameter_trailing_comma,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add only parameter",
        test_add_only_parameter,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add last parameter",
        test_add_last_parameter,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add parameter in the middle (multiline)",
        test_add_parameter_in_the_middle_multiline,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add multiple parameters",
        test_add_multiple_parameters,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add parameter with lifetime",
        test_add_parameter_with_lifetime,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add parameter with default type arguments",
        test_add_parameter_with_default_type_arguments,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add parameter to method",
        test_add_parameter_to_method,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add only parameter with default value",
        test_add_only_parameter_with_default_value,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add last parameter with default value",
        test_add_last_parameter_with_default_value,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test import default value type",
        test_import_default_value_type,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test don't import default value type from current module",
        test_don_t_import_default_value_type_from_current_module,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test import default value type inside path",
        test_import_default_value_type_inside_path,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test swap parameters",
        test_swap_parameters,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test swap method parameters",
        test_swap_method_parameters,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove only method parameter",
        test_remove_only_method_parameter,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test swap method parameters UFCS",
        test_swap_method_parameters_ufcs,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add method parameter UFCS",
        test_add_method_parameter_ufcs,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test delete method parameter UFCS",
        test_delete_method_parameter_ufcs,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test swap parameters with comments",
        test_swap_parameters_with_comments,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test swap arguments with comments",
        test_swap_arguments_with_comments,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test multiple move",
        test_multiple_move,
    );
    runner.register_ported("RsChangeSignatureTest", "test swap back", test_swap_back);
    runner.register_ported(
        "RsChangeSignatureTest",
        "test move and add parameter",
        test_move_and_add_parameter,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test rename parameter ident with ident",
        test_rename_parameter_ident_with_ident,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test rename parameter complex pat with ident",
        test_rename_parameter_complex_pat_with_ident,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test rename parameter ident with complex pat",
        test_rename_parameter_ident_with_complex_pat,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test change parameter type",
        test_change_parameter_type,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test wrong argument count",
        test_wrong_argument_count,
    );
    runner.register_ported("RsChangeSignatureTest", "test add async", test_add_async);
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove async",
        test_remove_async,
    );
    runner.register_ported("RsChangeSignatureTest", "test add unsafe", test_add_unsafe);
    runner.register_ported(
        "RsChangeSignatureTest",
        "test remove unsafe",
        test_remove_unsafe,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add async unsafe and visibility",
        test_add_async_unsafe_and_visibility,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test import return type in different module",
        test_import_return_type_in_different_module,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test don't import return type when used absolute path",
        test_don_t_import_return_type_when_used_absolute_path,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test import new parameter type in different module",
        test_import_new_parameter_type_in_different_module,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test import changed parameter type in different module",
        test_import_changed_parameter_type_in_different_module,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test name conflict module",
        test_name_conflict_module,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test name conflict impl",
        test_name_conflict_impl,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test name conflict trait",
        test_name_conflict_trait,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test name conflict extern",
        test_name_conflict_extern,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test visibility conflict function call",
        test_visibility_conflict_function_call,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test visibility conflict method call",
        test_visibility_conflict_method_call,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test no visibility conflict module",
        test_no_visibility_conflict_module,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test no visibility conflict disabled function",
        test_no_visibility_conflict_disabled_function,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test no visibility conflict restricted mod",
        test_no_visibility_conflict_restricted_mod,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test change overridden methods and usages when invoked on trait",
        test_change_overridden_methods_and_usages_when_invoked_on_trait,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test change overridden methods and usages when invoked on impl",
        test_change_overridden_methods_and_usages_when_invoked_on_impl,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test change called function",
        test_change_called_function,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test change nested called function",
        test_change_nested_called_function,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test change called method",
        test_change_called_method,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test do not import default type arguments",
        test_do_not_import_default_type_arguments,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test import aliased type",
        test_import_aliased_type,
    );
    runner.register_ported(
        "RsChangeSignatureTest",
        "test add self parameter to function",
        test_add_self_parameter_to_function,
    );
}
