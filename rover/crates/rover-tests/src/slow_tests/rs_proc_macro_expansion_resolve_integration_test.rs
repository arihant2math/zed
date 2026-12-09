//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/lang/resolve/RsProcMacroExpansionResolveIntegrationTest.kt

use super::PortedTest;
use rover_core::macros::proc::ProcMacroServerPool;
use rover_test_harness::file_tree::{FileTreeBuilder, ResolveExpectation, file_tree};
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::stdlib_cache::test_toolchain;
use rover_test_harness::toolchain::RsWithToolchainTestBase;

pub const CLASS: &str = "RsProcMacroExpansionResolveIntegrationTest";

/// `runTestRunnable` skips the tests without an executable expanding proc macros (the native
/// helper, or the expander of the toolchain), except on CI.
pub fn skip_test_reason(_base: &RsTestBase) -> Option<String> {
    let has_expander = test_toolchain().is_some_and(|toolchain| {
        toolchain.rustc_info.as_ref().is_some_and(|info| {
            ProcMacroServerPool::find_expander_executable_path(
                toolchain.toolchain.as_ref(),
                &info.sysroot,
            )
            .is_some()
        })
    });
    (!has_expander && std::env::var_os("CI").is_none())
        .then(|| "no native-helper executable".to_owned())
}

const fn proc_macro_test(method: &'static str, run: fn(&RsTestBase)) -> PortedTest {
    PortedTest {
        class: CLASS,
        method,
        run,
    }
}

pub const TESTS: &[PortedTest] = &[
    proc_macro_test(
        "test 2 cargo projects (proc macro is a separate cargo project)",
        test_2_cargo_projects_proc_macro_is_a_separate_cargo_project,
    ),
    proc_macro_test("test from crates_io", from_crates_io),
    proc_macro_test("test dev-dependency", dev_dependency),
    proc_macro_test(
        "test compilation error in workspace",
        compilation_error_in_workspace,
    ),
];

fn test_2_cargo_projects_proc_macro_is_a_separate_cargo_project(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let tree = file_tree(|b| {
            local_proc_macro_lib(b);
            b.dir("mylib", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "mylib"
                    version = "1.0.0"
                    edition = "2018"

                    [dependencies]
                    proc-macro-id = { path = "../proc-macro-id" }
                "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                        use proc_macro_id::id;

                        struct Foo;
                        impl Foo {
                            fn bar(&self) {}
                        }     //X

                        id! {
                            fn foo() -> Foo { Foo }
                        }

                        fn main() {
                            foo().bar()
                        }       //^
                    "#,
                    );
                });
            });
        });
        let prj = f.create_in(&tree, f.cargo_project_directory());
        f.attach_cargo_projects(&["proc-macro-id/Cargo.toml", "mylib/Cargo.toml"]);
        prj.check_reference_is_resolved(
            f.fixture(),
            "RsMethodCall",
            "mylib/src/lib.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn from_crates_io(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "mylib"
                version = "1.0.0"
                edition = "2018"

                [dependencies]
                proc-macro-id = "=1.0.1"
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "lib.rs",
                    r#"
                    use proc_macro_id::id;

                    struct Foo;
                    impl Foo {
                        fn bar(&self) {}
                    }     //X

                    id! {
                        fn foo() -> Foo { Foo }
                    }

                    fn main() {
                        foo().bar()
                    }       //^
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsMethodCall",
            "src/lib.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn dev_dependency(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            local_proc_macro_lib(b);
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "mylib"
                version = "1.0.0"
                edition = "2018"

                [dev-dependencies]
                proc-macro-id = { path = "proc-macro-id" }
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "lib.rs",
                    r#"
                    #[cfg(test)]
                    mod tests {
                        use proc_macro_id::id;

                        struct Foo;
                        impl Foo {
                            fn bar(&self) {}
                        }     //X

                        id! {
                            fn foo() -> Foo { Foo }
                        }

                        fn test() {
                            foo().bar()
                        }       //^
                    }
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsMethodCall",
            "src/lib.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn compilation_error_in_workspace(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            local_proc_macro_lib(b);
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "mylib"
                version = "1.0.0"
                edition = "2018"

                [dependencies]
                proc-macro-id = { path = "proc-macro-id" }
            "#,
            );
            b.rust(
                "build.rs",
                r#"
                fn main() { // compilation error
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "lib.rs",
                    r#"
                    use proc_macro_id::id;

                    struct Foo;
                    impl Foo {
                        fn bar(&self) {}
                    }     //X

                    id! {
                        fn foo() -> Foo { Foo }
                    }

                    fn test() {
                        foo().bar()
                    }       //^
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsMethodCall",
            "src/lib.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

/// `FileTreeBuilder.localProcMacroLib(dirName)`.
fn local_proc_macro_lib_in(b: &mut FileTreeBuilder, dir_name: &str) {
    b.dir(dir_name, |b| {
        b.toml(
            "Cargo.toml",
            r#"
                [package]
                name = "proc-macro-id"
                version = "1.0.0"
                edition = "2018"

                [lib]
                proc-macro = true

                [dependencies]
            "#,
        );
        b.dir("src", |b| {
            b.rust(
                "lib.rs",
                r#"
                    extern crate proc_macro;
                    use proc_macro::TokenStream;

                    #[proc_macro]
                    pub fn id(input: TokenStream) -> TokenStream {
                        return input;
                    }
                "#,
            );
        });
    });
}

fn local_proc_macro_lib(b: &mut FileTreeBuilder) {
    local_proc_macro_lib_in(b, "proc-macro-id");
}
