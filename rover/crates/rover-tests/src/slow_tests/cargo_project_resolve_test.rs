//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/lang/resolve/CargoProjectResolveTest.kt

use super::PortedTest;
use rover_base::openapiext::TestmarkPred;
use rover_test_harness::file_tree::{ResolveExpectation, file_tree};
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::toolchain::RsWithToolchainTestBase;
use rover_test_harness::util::{
    check_feature_disabled, check_feature_enabled, disable_cargo_feature, expect_failure,
    single_package,
};
use rustc_hash::FxHashSet;

use super::{remote_path, testmark, toolchain_test};

const CLASS: &str = "CargoProjectResolveTest";

pub const TESTS: &[PortedTest] = &[
    toolchain_test(
        CLASS,
        "test resolve external library which hides std crate",
        resolve_external_library_which_hides_std_crate,
    ),
    toolchain_test(
        CLASS,
        "test resolve external library which hides std crate in dependency",
        resolve_external_library_which_hides_std_crate_in_dependency,
    ),
    toolchain_test(CLASS, "test resolve local package", resolve_local_package),
    toolchain_test(
        CLASS,
        "test resolve local package under symlink",
        resolve_local_package_under_symlink,
    ),
    toolchain_test(CLASS, "test module relations", module_relations),
    toolchain_test(
        CLASS,
        "test module relations when cargo project is under symlink",
        module_relations_when_cargo_project_is_under_symlink,
    ),
    toolchain_test(
        CLASS,
        "test module relations when parent of cargo project is under symlink",
        module_relations_when_parent_of_cargo_project_is_under_symlink,
    ),
    toolchain_test(CLASS, "test kebab-case", kebab_case),
    toolchain_test(CLASS, "test case insensitive mods", case_insensitive_mods),
    toolchain_test(CLASS, "test winapi torture (value)", winapi_torture_value),
    toolchain_test(CLASS, "test winapi torture (type)", winapi_torture_type),
    toolchain_test(
        CLASS,
        "test multiversion crate resolve",
        multiversion_crate_resolve,
    ),
    toolchain_test(CLASS, "test cargo rename", cargo_rename),
    toolchain_test(
        CLASS,
        "test cargo rename of local dependency",
        cargo_rename_of_local_dependency,
    ),
    toolchain_test(
        CLASS,
        "test cargo rename of local dependency with custom lib target name",
        cargo_rename_of_local_dependency_with_custom_lib_target_name,
    ),
    toolchain_test(CLASS, "test custom target path", custom_target_path),
    toolchain_test(CLASS, "test disabled cfg feature", disabled_cfg_feature),
    toolchain_test(CLASS, "test enabled cfg feature", enabled_cfg_feature),
    toolchain_test(
        CLASS,
        "test enabled cfg feature in renamed package",
        enabled_cfg_feature_in_renamed_package,
    ),
    toolchain_test(
        CLASS,
        "test duplicate dependency with and without rename with different cargo features",
        duplicate_dependency_with_and_without_rename_with_different_cargo_features,
    ),
    toolchain_test(
        CLASS,
        "test enabled cfg feature with changed target name",
        enabled_cfg_feature_with_changed_target_name,
    ),
    toolchain_test(
        CLASS,
        "test 2 cargo projects with common dependency with different features",
        test_2_cargo_projects_with_common_dependency_with_different_features,
    ),
    toolchain_test(
        CLASS,
        "test cargo features namespaced dependencies and weak dependency features",
        cargo_features_namespaced_dependencies_and_weak_dependency_features,
    ),
    toolchain_test(CLASS, "test cyclic dev deps", cyclic_dev_deps),
    toolchain_test(
        CLASS,
        "test build-dependency is resolved in 'build rs' and not resolved in 'main rs'",
        build_dependency_is_resolved_in_build_rs_and_not_resolved_in_main_rs,
    ),
    toolchain_test(
        CLASS,
        "test normal dependency is not resolved in 'build rs' and resolved in 'main rs'",
        normal_dependency_is_not_resolved_in_build_rs_and_resolved_in_main_rs,
    ),
    toolchain_test(CLASS, "test stdlib in 'build rs'", stdlib_in_build_rs),
    toolchain_test(CLASS, "test change crate name", change_crate_name),
    toolchain_test(CLASS, "test change dependency name", change_dependency_name),
    toolchain_test(
        CLASS,
        "test remove crate from workspace",
        remove_crate_from_workspace,
    ),
    toolchain_test(
        CLASS,
        "test file outside of a package root",
        file_outside_of_a_package_root,
    ),
];

fn resolve_external_library_which_hides_std_crate(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "intellij-rust-test"
            version = "0.1.0"
            authors = []

            [dependencies]
            libc = "=0.2.30"
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                extern crate libc;
                use libc::int8_t;
                          //^
            "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn resolve_external_library_which_hides_std_crate_in_dependency(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let test_project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []

                [dependencies]
                foo = { path = "./foo" }
            "#,
            );
            b.dir("src", |b| {
                b.rust("lib.rs", "");
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "foo"
                    version = "0.1.0"
                    authors = []

                    [dependencies]
                    libc = "=0.2.30"
                "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                        extern crate libc;
                        use libc::int8_t;
                                  //^
                    "#,
                    );
                });
            });
        });
        test_project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "foo/src/lib.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn resolve_local_package(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"
            authors = []

            [dependencies]
            foo = { path = "./foo" }
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                extern crate foo;
                mod bar;

                fn main() {
                    foo::hello();
                }       //^
            "#,
                );
                b.rust(
                    "bar.rs",
                    r#"
                use foo::hello;

                pub fn bar() {
                    hello();
                }   //^
            "#,
                );
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo"
                version = "0.1.0"
                authors = []
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    pub fn hello() {}
                "#,
                    );
                });
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/bar.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn resolve_local_package_under_symlink(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let tree = file_tree(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"
            authors = []

            [dependencies]
            foo = { path = "./foo" }
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                extern crate foo;
                mod bar;

                fn main() {
                    foo::hello();
                }       //^
            "#,
                );
                b.rust(
                    "bar.rs",
                    r#"
                use foo::hello;

                pub fn bar() {
                    hello();
                }   //^
            "#,
                );
            });
            b.symlink("foo", "foo2");
            b.dir("foo2", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo"
                version = "0.1.0"
                authors = []
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    pub fn hello() {}
                "#,
                    );
                });
            });
        });
        // Symlinks doesn't work on Windows CI for some reason
        if cfg!(windows) {
            return;
        }
        let project = f.create(&tree);
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/bar.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn module_relations(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "mods"
            version = "0.1.0"
            authors = []

            [dependencies]
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "lib.rs",
                    r#"
                mod foo;

                pub struct S;
            "#,
                );
                b.rust(
                    "foo.rs",
                    r#"
                use S;
                  //^
            "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/foo.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn module_relations_when_cargo_project_is_under_symlink(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let tree = file_tree(|b| {
            b.symlink("foo", "symlink_target");
            b.dir("symlink_target", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "mods"
                version = "0.1.0"
                authors = []

                [dependencies]
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    mod foo;

                    pub struct S;
                "#,
                    );
                    b.rust(
                        "foo.rs",
                        r#"
                    use S;
                      //^
                "#,
                    );
                });
            });
        });
        // Symlinks doesn't work on Windows CI for some reason
        if cfg!(windows) {
            return;
        }
        let p = f.create_in(&tree, f.cargo_project_directory());
        f.attach_cargo_project("foo/Cargo.toml");
        f.exclude_directory_from_index("symlink_target");
        p.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "foo/src/foo.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn module_relations_when_parent_of_cargo_project_is_under_symlink(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let tree = file_tree(|b| {
            b.symlink("symlink_source", "symlink_target");
            b.dir("symlink_target", |b| {
                b.dir("project", |b| {
                    b.toml(
                        "Cargo.toml",
                        r#"
                [package]
                name = "mods"
                version = "0.1.0"
                authors = []

                [dependencies]
            "#,
                    );
                    b.dir("src", |b| {
                        b.rust(
                            "lib.rs",
                            r#"
                        mod foo;

                        pub struct S;
                "#,
                        );
                        b.rust(
                            "foo.rs",
                            r#"
                        use S;
                          //^
                "#,
                        );
                    });
                });
            });
        });
        // Symlinks doesn't work on Windows CI for some reason
        if cfg!(windows) {
            return;
        }
        let p = f.create_in(&tree, f.cargo_project_directory());
        f.attach_cargo_project("symlink_source/project/Cargo.toml");
        f.exclude_directory_from_index("symlink_target/project");
        p.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "symlink_source/project/src/foo.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn kebab_case(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "kebab-case"
            version = "0.1.0"
            authors = []

            [dependencies]
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                extern crate kebab_case;

                fn main() {
                    kebab_case::foo();
                }              //^
            "#,
                );
                b.rust("lib.rs", "pub fn foo() { }");
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn case_insensitive_mods(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        if !cfg!(windows) {
            return;
        }
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "mods"
                version = "0.1.0"
                authors = []

                [dependencies]
            "#,
            );
            b.dir("src", |b| {
                b.rust("lib.rs", "mod foo; mod bar;");
                b.rust("FOO.rs", "pub struct Spam;");
                b.rust(
                    "BAR.rs",
                    r#"
                    use foo::Spam;
                             //^
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/BAR.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn winapi_torture_value(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"
            authors = []

            [dependencies]
            winapi = "0.2"
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                extern crate winapi;
                use winapi::*;

                fn main() {
                    let _ = foo;
                }          //^
            "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::UNRESOLVED,
        );
    });
}

fn winapi_torture_type(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"
            authors = []

            [dependencies]
            winapi = "0.2"
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                extern crate winapi;
                use winapi::*;

                fn main() {
                    let a: Foo;
                }         //^
            "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::UNRESOLVED,
        );
    });
}

fn multiversion_crate_resolve(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [workspace]
            members = ["hello"]
        "#,
            );
            b.dir("hello", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "hello"
                version = "0.1.0"
                workspace = "../"

                [dependencies]
                rand = "=0.3.14"
                bar = { version = "7.0.0", path = "../bar" }
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "main.rs",
                        r#"
                    extern crate rand;
                    extern crate bar;
                    fn main() {
                        let _ = rand::thread_rng();
                                      //^
                    }
                "#,
                    );
                });
            });
            b.dir("bar", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "bar"
                version = "7.0.0"

                [dependencies]
                rand = { version = "54.0.0", path="../rand" }
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    extern crate rand;
                    fn bar() {
                        let _ = rand::thread_rng();
                                      //^
                    }
                "#,
                    );
                });
            });
            b.dir("rand", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "rand"
                version = "54.0.0"
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    pub fn thread_rng() -> u32 { 42 }
            "#,
                    );
                });
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "hello/src/main.rs",
            ResolveExpectation::to_crate("rand 0.3.14"),
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "bar/src/lib.rs",
            ResolveExpectation::to_crate("rand 54.0.0"),
        );
    });
}

fn cargo_rename(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "intellij-rust-test"
            version = "0.1.0"
            authors = []
            edition = "2018"

            [dependencies]
            my_log = { package = "log", version = "=0.4.7" }
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                use my_log::Log;
                    //^
            "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_crate("log 0.4.7"),
        );
    });
}

fn cargo_rename_of_local_dependency(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "intellij-rust-test"
            version = "0.1.0"
            authors = []
            edition = "2018"

            [dependencies]
            bar = { package = "foo", path = "./foo" }
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                use bar::foo;
                    //^
            "#,
                );
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo"
                version = "0.1.0"
                authors = []
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    pub fn foo() {}
                "#,
                    );
                });
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn cargo_rename_of_local_dependency_with_custom_lib_target_name(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "intellij-rust-test"
            version = "0.1.0"
            authors = []
            edition = "2018"

            [dependencies]
            bar = { package = "foo", path = "./foo" }
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                use bar::foo;
                    //^
            "#,
                );
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo"
                version = "0.1.0"
                authors = []

                [lib]
                name = "lib_foo"
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    pub fn foo() {}
                "#,
                    );
                });
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn custom_target_path(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let library_dir = f.new_temp_dir();
        let library = file_tree(|b| {
            b.dir("cargo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "foo"
                    version = "0.1.0"
                    authors = []

                    [lib]
                    path = "../lib.rs"
                "#,
                );
            });
            b.rust(
                "lib.rs",
                r#"
                mod qqq {
                    pub fn baz() {}
                }
                pub mod bar;
            "#,
            );
            b.rust(
                "bar.rs",
                r#"
                pub use super::qqq::baz;
            "#,
            );
        });
        let library = f.create_in(&library, &library_dir);
        let library_path = remote_path(&library.root.join("cargo"));
        let test_project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                &format!(
                    r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []

                [dependencies]
                foo = {{ path = "{library_path}" }}
            "#
                ),
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                    extern crate foo;

                    use foo::bar::baz;

                    fn main() {
                        baz();
                        //^
                    }
                "#,
                );
            });
        });
        test_project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn disabled_cfg_feature(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"

            [dependencies]
            foo = { path = "./foo", features = [] }
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                extern crate foo;
                fn main() {
                    let _ = foo::bar();
                               //^
                }
            "#,
                );
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo"
                version = "1.0.0"

                [features]
                foobar = []
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    #[cfg(feature="foobar")]
                    pub fn bar() -> u32 { 42 }
                "#,
                    );
                });
            });
        });
        check_feature_disabled(
            &single_package(f.cargo_projects(), "foo"),
            &"foobar".to_owned(),
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::UNRESOLVED,
        );
    });
}

fn enabled_cfg_feature(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"

            [dependencies]
            foo = { path = "./foo", features = ["foobar"] }
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                extern crate foo;
                fn main() {
                    let _ = foo::bar();
                               //^
                }
            "#,
                );
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo"
                version = "1.0.0"

                [features]
                foobar = []
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    #[cfg(feature="foobar")]
                    pub fn bar() -> u32 { 42 }
                "#,
                    );
                });
            });
        });
        check_feature_enabled(
            &single_package(f.cargo_projects(), "foo"),
            &"foobar".to_owned(),
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn enabled_cfg_feature_in_renamed_package(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"
            edition = "2018"

            [dependencies]
            foo = { path = "./foo", features = ["foo_feature"] }
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                fn main() {
                    let _ = foo::bar();
                               //^
                }
            "#,
                );
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo"
                version = "1.0.0"
                edition = "2018"

                [features]
                foo_feature = ["bar-renamed/bar_feature"]

                [dependencies.bar-renamed]
                package = "bar"
                path = "../bar"
                optional = true
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    #[cfg(feature="bar-renamed")]
                    pub use bar_renamed::bar;
                "#,
                    );
                });
            });
            b.dir("bar", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "bar"
                version = "1.0.0"

                [features]
                bar_feature = []
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    #[cfg(feature="bar_feature")]
                    pub fn bar() -> u32 { 42 }
                "#,
                    );
                });
            });
        });
        check_feature_enabled(
            &single_package(f.cargo_projects(), "foo"),
            &"foo_feature".to_owned(),
        );
        check_feature_enabled(
            &single_package(f.cargo_projects(), "foo"),
            &"bar-renamed".to_owned(),
        );
        check_feature_enabled(
            &single_package(f.cargo_projects(), "bar"),
            &"bar_feature".to_owned(),
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn duplicate_dependency_with_and_without_rename_with_different_cargo_features(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"
            edition = "2018"

            [dependencies]
            foo = { path = "./foo", features = ["bar-renamed"] }
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                fn main() {
                    let _ = foo::bar();
                               //^
                }
            "#,
                );
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo"
                version = "1.0.0"
                edition = "2018"

                [dependencies.bar] # Disabled
                path = "../bar"
                features = ["bar_feature"]
                optional = true

                [dependencies.bar-renamed] # Enabled
                package = "bar"
                path = "../bar"
                optional = true
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    #[cfg(feature="bar-renamed")]
                    pub use bar_renamed::bar;
                "#,
                    );
                });
            });
            b.dir("bar", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "bar"
                version = "1.0.0"

                [features]
                bar_feature = [] # Disabled
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    #[cfg(not(feature="bar_feature"))]
                    pub fn bar() -> u32 { 42 }
                "#,
                    );
                });
            });
        });
        check_feature_enabled(
            &single_package(f.cargo_projects(), "foo"),
            &"bar-renamed".to_owned(),
        );
        check_feature_disabled(
            &single_package(f.cargo_projects(), "foo"),
            &"bar".to_owned(),
        );
        check_feature_disabled(
            &single_package(f.cargo_projects(), "bar"),
            &"bar_feature".to_owned(),
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn enabled_cfg_feature_with_changed_target_name(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"
            edition = "2018"

            [dependencies]
            foo = { path = "./foo", features = ["foo_feature"] }
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                fn main() {
                    let _ = foo::bar();
                               //^
                }
            "#,
                );
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo"
                version = "1.0.0"
                edition = "2018"

                [features]
                foo_feature = ["bar/bar_feature"]

                [dependencies]
                bar = { path = "../bar"}
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    pub use bar_target::bar;
                "#,
                    );
                });
            });
            b.dir("bar", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "bar"
                version = "1.0.0"

                [lib]
                path = "src/lib.rs"
                name = "bar_target"

                [features]
                bar_feature = []
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    #[cfg(feature="bar_feature")]
                    pub fn bar() -> u32 { 42 }
                "#,
                    );
                });
            });
        });
        check_feature_enabled(
            &single_package(f.cargo_projects(), "foo"),
            &"foo_feature".to_owned(),
        );
        check_feature_enabled(
            &single_package(f.cargo_projects(), "bar"),
            &"bar_feature".to_owned(),
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn test_2_cargo_projects_with_common_dependency_with_different_features(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let tree = file_tree(|b| {
            b.dir("project_1", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "project_1"
                version = "0.1.0"
                authors = []

                [dependencies]
                common_dep = { path = "../common_dep", features = ["foo"] }
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "main.rs",
                        r#"
                    extern crate common_dep;
                    fn main() {
                        common_dep::foo();
                    }              //^
                "#,
                    );
                });
            });
            b.dir("project_2", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "project_2"
                version = "0.1.0"
                authors = []

                [dependencies]
                common_dep = { path = "../common_dep", features = ["bar"] }
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "main.rs",
                        r#"
                    extern crate common_dep;
                    fn main() {
                        common_dep::bar();
                    }              //^
                "#,
                    );
                });
            });
            b.dir("common_dep", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "common_dep"
                version = "0.1.0"
                authors = []

                [dependencies]

                [features]
                foo = []
                bar = []
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    #[cfg(feature = "foo")]
                    pub fn foo() {}
                    #[cfg(feature = "bar")]
                    pub fn bar() {}
                "#,
                    );
                });
            });
        });
        let prj = f.create_in(&tree, f.cargo_project_directory());
        f.attach_cargo_projects(&["project_1/Cargo.toml", "project_2/Cargo.toml"]);
        prj.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "project_1/src/main.rs",
            ResolveExpectation::RESOLVED,
        );
        prj.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "project_2/src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn cargo_features_namespaced_dependencies_and_weak_dependency_features(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"

            [features]
            feature_foo = ["dep:foo"]
            feature_baz = ["foo?/baz"]

            [dependencies]
            foo = { path = "./foo", optional = true }
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                fn main() {
                    foo::foo_fn();
                }       //^
            "#,
                );
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo"
                version = "0.1.0"

                [features]
                baz = []
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    #[cfg(feature = "baz")]
                    pub fn foo_fn() {}
                "#,
                    );
                });
            });
            b.dir("bar", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "bar"
                version = "0.1.0"
            "#,
                );
                b.dir("src", |b| {
                    b.rust("lib.rs", "pub fn bar_fn() {}");
                });
            });
        });
        let hello_pkg = single_package(f.cargo_projects(), "hello");
        assert_eq!(
            FxHashSet::from_iter(["feature_foo".to_owned(), "feature_baz".to_owned()]),
            hello_pkg
                .feature_state()
                .keys()
                .cloned()
                .collect::<FxHashSet<_>>()
        );
        check_feature_enabled(&hello_pkg, &"feature_foo".to_owned());
        check_feature_enabled(&hello_pkg, &"feature_baz".to_owned());
        check_feature_enabled(
            &single_package(f.cargo_projects(), "foo"),
            &"baz".to_owned(),
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
        disable_cargo_feature(f.cargo_projects(), "hello", "feature_foo");
        disable_cargo_feature(f.cargo_projects(), "hello", "feature_baz");
        check_feature_disabled(
            &single_package(f.cargo_projects(), "foo"),
            &"baz".to_owned(),
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::UNRESOLVED,
        );
    });
}

fn cyclic_dev_deps(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        expect_failure(|| {
            let project = f.build_project(|b| {
                b.toml(
                    "Cargo.toml",
                    r#"
            [package]
            name = "hello"
            version = "0.1.0"
            build = "build.rs"

            [dev-dependencies]
            foo = { path = "./foo" }
        "#,
                );
                b.dir("tests", |b| {
                    b.rust(
                        "main.rs",
                        r#"
                extern crate foo;
                fn main() {
                    foo::bar();
                }       //^
            "#,
                    );
                });
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                pub fn bar() {}
                #[test]
                fn test() {
                    extern crate foo;
                    foo::bar();
                }      //^
            "#,
                    );
                });
                b.dir("foo", |b| {
                    b.toml(
                        "Cargo.toml",
                        r#"
                [package]
                name = "foo"
                version = "1.0.0"

                [dependencies]
                hello = { path = "../" }
            "#,
                    );
                    b.dir("src", |b| {
                        b.rust(
                            "lib.rs",
                            r#"
                    extern crate hello;
                    pub use hello::bar;
                "#,
                        );
                    });
                });
            });
            testmark(f, "CrateGraphTestmarks.CyclicDevDependency").check_hit(|| {
                project.check_reference_is_resolved(
                    f.fixture(),
                    "RsPath",
                    "tests/main.rs",
                    ResolveExpectation::RESOLVED,
                );
                project.check_reference_is_resolved(
                    f.fixture(),
                    "RsPath",
                    "src/lib.rs",
                    ResolveExpectation::RESOLVED,
                );
            });
        });
    });
}

fn build_dependency_is_resolved_in_build_rs_and_not_resolved_in_main_rs(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"
            build = "build.rs"

            [build-dependencies]
            foo = { path = "./foo" }
        "#,
            );
            b.rust(
                "build.rs",
                r#"
            extern crate foo;
            fn main() {
                foo::bar();
            }      //^
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                extern crate foo;
                fn main() {
                    foo::bar();
                }      //^
            "#,
                );
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo"
                version = "1.0.0"
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    pub fn bar() {}
                "#,
                    );
                });
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "build.rs",
            ResolveExpectation::RESOLVED,
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::UNRESOLVED,
        );
    });
}

fn normal_dependency_is_not_resolved_in_build_rs_and_resolved_in_main_rs(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"
            build = "build.rs"

            [dependencies]
            foo = { path = "./foo" }
        "#,
            );
            b.rust(
                "build.rs",
                r#"
            extern crate foo;
            fn main() {
                foo::bar();
            }      //^
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                extern crate foo;
                fn main() {
                    foo::bar();
                }      //^
            "#,
                );
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo"
                version = "1.0.0"
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    pub fn bar() {}
                "#,
                    );
                });
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "build.rs",
            ResolveExpectation::UNRESOLVED,
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn stdlib_in_build_rs(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"
            build = "build.rs"
        "#,
            );
            b.rust(
                "build.rs",
                r#"
            fn main() {
                std::mem::size_of::<i32>();
            }             //^
        "#,
            );
            b.dir("src", |b| {
                b.rust("main.rs", "");
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "build.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn change_crate_name(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"

            [lib]
            name = "foo1"
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                fn main() {
                    foo2::func();
                }       //^
            "#,
                );
                b.rust("lib.rs", "pub fn func() {}");
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::UNRESOLVED,
        );
        f.save_text(
            "Cargo.toml",
            &f.load_text("Cargo.toml").replace("foo1", "foo2"),
        );
        f.refresh_all_projects();
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn change_dependency_name(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [package]
            name = "hello"
            version = "0.1.0"

            [dependencies]
            foo1 = { path = "./foo", package = "foo" }
        "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                fn main() {
                    foo2::func();
                }       //^
            "#,
                );
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo"
                version = "0.1.0"
            "#,
                );
                b.dir("src", |b| {
                    b.rust("lib.rs", "pub fn func() {}");
                });
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::UNRESOLVED,
        );
        let text_old = r#"foo1 = { path = "./foo", package = "foo" }"#;
        let text_new = r#"foo2 = { path = "./foo", package = "foo" }"#;
        f.save_text(
            "Cargo.toml",
            &f.load_text("Cargo.toml").replace(text_old, text_new),
        );
        f.refresh_all_projects();
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn remove_crate_from_workspace(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
            [workspace]
            members = [
                "foo1",
                "foo2"
            ]
        "#,
            );
            b.dir("foo1", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo1"
                version = "0.1.0"
            "#,
                );
                b.dir("src", |b| {
                    b.rust("lib.rs", "");
                });
            });
            b.dir("foo2", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "foo2"
                version = "0.1.0"
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "main.rs",
                        r#"
                    fn main() {
                        func();
                    } //^
                    fn func() {}
                "#,
                    );
                });
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "foo2/src/main.rs",
            ResolveExpectation::RESOLVED,
        );
        f.save_text(
            "Cargo.toml",
            &f.load_text("Cargo.toml").replace(r#""foo2""#, ""),
        );
        f.refresh_all_projects();
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "foo2/src/main.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn file_outside_of_a_package_root(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.dir("cargo-package", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                [package]
                name = "cargo-package"
                version = "0.1.0"
            "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                    fn func() {}

                    #[path = "../../outside/foo.rs"]
                    mod foo;
                "#,
                    );
                });
            });
            b.dir("outside", |b| {
                b.rust(
                    "foo.rs",
                    r#"
                fn main() {
                    crate::func();
                }        //^

            "#,
                );
            });
        });
        f.attach_cargo_project("cargo-package/Cargo.toml");
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "outside/foo.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}
