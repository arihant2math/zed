//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/lang/resolve/CargoGeneratedItemsResolveTest.kt

use std::sync::atomic::Ordering;

use super::PortedTest;
use rover_cargo::toolchain::tools::USE_BUILD_SCRIPT_WRAPPER;
use rover_test_harness::file_tree::{ResolveExpectation, file_tree};
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::toolchain::RsWithToolchainTestBase;

use super::{local_path, remote_path, toolchain_test};

const CLASS: &str = "CargoGeneratedItemsResolveTest";

const MAIN_RS: &str = r#"
            include!(concat!(env!("OUT_DIR"), "/hello.rs"));
            fn main() {
                println!("{}", message());
                               //^
            }
        "#;

const BUILD_RS: &str = r#"
            use std::env;
            use std::fs::File;
            use std::io::Write;
            use std::path::Path;

            fn main() {
                let out_dir = env::var("OUT_DIR").unwrap();
                let dest_path = Path::new(&out_dir).join("hello.rs");
                let mut f = File::create(&dest_path).unwrap();

                f.write_all(b"
                    pub fn message() -> &'static str {
                        \"Hello, World!\"
                    }",
                ).unwrap();
            }
        "#;

pub const TESTS: &[PortedTest] = &[
    toolchain_test(
        CLASS,
        "test include in workspace project",
        include_in_workspace_project,
    ),
    toolchain_test(
        CLASS,
        "test do not overflow stack 1",
        do_not_overflow_stack_1,
    ),
    toolchain_test(
        CLASS,
        "test do not overflow stack 2",
        do_not_overflow_stack_2,
    ),
    toolchain_test(CLASS, "test include in dependency", include_in_dependency),
    toolchain_test(
        CLASS,
        "test include with build script info with invalid code",
        include_with_build_script_info_with_invalid_code,
    ),
    toolchain_test(CLASS, "test generated cfg option", generated_cfg_option),
    toolchain_test(CLASS, "test generated feature", generated_feature),
    toolchain_test(
        CLASS,
        "test custom generated feature",
        custom_generated_feature,
    ),
    toolchain_test(
        CLASS,
        "test generated cfg option with the same name as compiler one",
        generated_cfg_option_with_the_same_name_as_compiler_one,
    ),
    toolchain_test(
        CLASS,
        "test generated custom feature with the same name as compiler one",
        generated_custom_feature_with_the_same_name_as_compiler_one,
    ),
    toolchain_test(
        CLASS,
        "test generated environment variables",
        generated_environment_variables,
    ),
    toolchain_test(
        CLASS,
        "test generated environment variables 2",
        generated_environment_variables_2,
    ),
    toolchain_test(
        CLASS,
        "test include without file name in literal",
        include_without_file_name_in_literal,
    ),
    toolchain_test(
        CLASS,
        "test include without file name in literal 2",
        include_without_file_name_in_literal_2,
    ),
    toolchain_test(
        CLASS,
        "test do not fail on compilation error",
        do_not_fail_on_compilation_error,
    ),
    toolchain_test(
        CLASS,
        "test panic in workspace build script",
        panic_in_workspace_build_script,
    ),
    toolchain_test(
        CLASS,
        "test custom target directory location",
        custom_target_directory_location,
    ),
    toolchain_test(CLASS, "test workspace with package", workspace_with_package),
    toolchain_test(CLASS, "test generated impl block", generated_impl_block),
    toolchain_test(
        CLASS,
        "test crate with examples only",
        crate_with_examples_only,
    ),
    toolchain_test(
        CLASS,
        "test include large generated file",
        include_large_generated_file,
    ),
    toolchain_test(
        CLASS,
        "test include large generated file in a subdirectory",
        include_large_generated_file_in_a_subdirectory,
    ),
    toolchain_test(
        CLASS,
        "test rustc invoked from a build script is not always succeed during sync",
        rustc_invoked_from_a_build_script_is_not_always_succeed_during_sync,
    ),
];

fn include_in_workspace_project(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.rust("build.rs", BUILD_RS);
            b.dir("src", |b| {
                b.rust("main.rs", MAIN_RS);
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

fn do_not_overflow_stack_1(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.rust(
                "build.rs",
                r#"
                use std::env;
                use std::fs::File;
                use std::io::Write;
                use std::path::Path;

                fn main() {
                    let out_dir = env::var("OUT_DIR").unwrap();
                    let dest_path = Path::new(&out_dir).join("main.rs");
                    let mut f = File::create(&dest_path).unwrap();

                    f.write_all(b"
                        pub fn message() -> &'static str {
                            \"Hello, World!\"
                        }",
                    ).unwrap();
                }
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                    include!(concat!(env!("OUT_DIR"), "/main.rs"));

                    fn main() {
                        println!("{}", message());
                                        //^
                    }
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

fn do_not_overflow_stack_2(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [workspace]
                members = [
                    "intellij-rust-test-1",
                    "intellij-rust-test-2"
                ]
            "#,
            );
            b.dir("intellij-rust-test-1", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "intellij-rust-test-1"
                    version = "0.1.0"
                    authors = []

                "#,
                );
                b.rust(
                    "build.rs",
                    r#"
                    use std::env;
                    use std::fs::File;
                    use std::io::Write;
                    use std::path::Path;

                    fn main() {
                        let out_dir = env::var("OUT_DIR").unwrap();
                        let dest_path = Path::new(&out_dir).join("lib.rs");
                        let mut f = File::create(&dest_path).unwrap();

                        f.write_all(b"
                            pub fn message() -> &'static str {
                                \"Hello, World!\"
                            }",
                        ).unwrap();
                    }
                "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                        include!(concat!(env!("OUT_DIR"), "/lib.rs"));

                        fn main() {
                            println!("{}", message());
                                            //^
                        }
                    "#,
                    );
                });
            });
            b.dir("intellij-rust-test-2", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "intellij-rust-test-2"
                    version = "0.1.0"
                    authors = []
                "#,
                );
                b.rust(
                    "build.rs",
                    r#"
                    use std::env;
                    use std::fs::File;
                    use std::path::Path;

                    fn main() {
                        let out_dir = env::var("OUT_DIR").unwrap();
                        let dest_path = Path::new(&out_dir).join("lib.rs");
                        let mut f = File::create(&dest_path).unwrap();
                    }
                "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                        include!(concat!(env!("OUT_DIR"), "/lib.rs"));
                    "#,
                    );
                });
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "intellij-rust-test-1/src/lib.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn include_in_dependency(base: &RsTestBase) {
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
                code-generation-example = "0.1.0"
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "lib.rs",
                    r#"
                    fn main() {
                        println!("{}", code_generation_example::message());
                                                               //^
                    }
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/lib.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn include_with_build_script_info_with_invalid_code(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        assert!(USE_BUILD_SCRIPT_WRAPPER.load(Ordering::Relaxed));
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []

                [dependencies]
                code-generation-example = "0.1.0"
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "lib.rs",
                    r#"
                    fn main() {
                        println!("{}", code_generation_example::message());
                                                               //^
                        some syntax errors here
                    }
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/lib.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}

fn generated_cfg_option(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let library_dir = f.new_temp_dir();
        let library = file_tree(|b| {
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
                    #[cfg(not(has_generated_feature))]
                    mod disabled;
                    #[cfg(has_generated_feature)]
                    mod enabled;

                    #[cfg(not(has_generated_feature))]
                    pub use disabled::function_under_cfg;
                    #[cfg(has_generated_feature)]
                    pub use enabled::function_under_cfg;
                "#,
                );
                b.rust(
                    "disabled.rs",
                    r#"
                    pub fn function_under_cfg() {
                        println!("'has_generated_feature' is disabled")
                    }
                "#,
                );
                b.rust(
                    "enabled.rs",
                    r#"
                    pub fn function_under_cfg() {
                        println!("'has_generated_feature' is enabled")
                    }
                "#,
                );
            });
            b.rust(
                "build.rs",
                r#"
                fn main() {
                    println!("cargo:rustc-cfg=has_generated_feature");
                }
            "#,
            );
        });
        let library = f.create_in(&library, &library_dir);
        let library_path = remote_path(&library.root);
        let project = f.build_project(|b| {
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
                    use foo::function_under_cfg;
                    fn main() {
                        function_under_cfg();
                              //^
                    }
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_file(".../src/enabled.rs"),
        );
    });
}

fn generated_feature(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let library_dir = f.new_temp_dir();
        let library = file_tree(|b| {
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
                    #[cfg(not(feature = "generated_feature"))]
                    mod disabled;
                    #[cfg(feature = "generated_feature")]
                    mod enabled;

                    #[cfg(not(feature = "generated_feature"))]
                    pub use disabled::function_under_feature;
                    #[cfg(feature = "generated_feature")]
                    pub use enabled::function_under_feature;
                "#,
                );
                b.rust(
                    "disabled.rs",
                    r#"
                    pub fn function_under_feature() {
                        println!("'generated_feature' is disabled")
                    }
                "#,
                );
                b.rust(
                    "enabled.rs",
                    r#"
                    pub fn function_under_feature() {
                        println!("'generated_feature' is enabled")
                    }
                "#,
                );
            });
            b.rust(
                "build.rs",
                r#"
                fn main() {
                    println!("cargo:rustc-cfg=feature=\"generated_feature\"");
                }
            "#,
            );
        });
        let library = f.create_in(&library, &library_dir);
        let library_path = remote_path(&library.root);
        let project = f.build_project(|b| {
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
                    use foo::function_under_feature;
                    fn main() {
                        function_under_feature();
                              //^
                    }
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_file(".../src/enabled.rs"),
        );
    });
}

fn custom_generated_feature(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let library_dir = f.new_temp_dir();
        let library = file_tree(|b| {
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
                    #[cfg(not(generated_feature_key = "generated_feature_value"))]
                    mod disabled;
                    #[cfg(generated_feature_key = "generated_feature_value")]
                    mod enabled;

                    #[cfg(not(generated_feature_key = "generated_feature_value"))]
                    pub use disabled::function_under_custom_feature;
                    #[cfg(generated_feature_key = "generated_feature_value")]
                    pub use enabled::function_under_custom_feature;
                "#,
                );
                b.rust(
                    "disabled.rs",
                    r#"
                    pub fn function_under_custom_feature() {
                        println!("custom generated feature is disabled")
                    }
                "#,
                );
                b.rust(
                    "enabled.rs",
                    r#"
                    pub fn function_under_custom_feature() {
                        println!("custom generated feature is enabled")
                    }
                "#,
                );
            });
            b.rust(
                "build.rs",
                r#"
                fn main() {
                    println!("cargo:rustc-cfg=generated_feature_key=\"generated_feature_value\"");
                }
            "#,
            );
        });
        let library = f.create_in(&library, &library_dir);
        let library_path = remote_path(&library.root);
        let project = f.build_project(|b| {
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
                    use foo::function_under_custom_feature;
                    fn main() {
                        function_under_custom_feature();
                              //^
                    }
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_file(".../src/enabled.rs"),
        );
    });
}

fn generated_cfg_option_with_the_same_name_as_compiler_one(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let library_dir = f.new_temp_dir();
        let library = file_tree(|b| {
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
                    #[cfg(not(windows))]
                    mod disabled;
                    #[cfg(windows)]
                    mod enabled;

                    #[cfg(not(windows))]
                    pub use disabled::function_under_cfg;
                    #[cfg(windows)]
                    pub use enabled::function_under_cfg;
                "#,
                );
                b.rust(
                    "disabled.rs",
                    r#"
                    pub fn function_under_cfg() {
                        println!("custom generated cfg option is disabled")
                    }
                "#,
                );
                b.rust(
                    "enabled.rs",
                    r#"
                    pub fn function_under_cfg() {
                        println!("custom generated cfg option is enabled")
                    }
                "#,
                );
            });
            b.rust(
                "build.rs",
                r#"
                fn main() {
                    println!("cargo:rustc-cfg=windows");
                }
            "#,
            );
        });
        let library = f.create_in(&library, &library_dir);
        let library_path = remote_path(&library.root);
        let project = f.build_project(|b| {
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
                    use foo::function_under_cfg;
                    fn main() {
                        function_under_cfg();
                              //^
                    }
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_file(".../src/enabled.rs"),
        );
    });
}

fn generated_custom_feature_with_the_same_name_as_compiler_one(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let library_dir = f.new_temp_dir();
        let library = file_tree(|b| {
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
                    #[cfg(not(target_family = "windows"))]
                    mod disabled;
                    #[cfg(target_family = "windows")]
                    mod enabled;

                    #[cfg(not(target_family = "windows"))]
                    pub use disabled::function_under_cfg;
                    #[cfg(target_family = "windows")]
                    pub use enabled::function_under_cfg;
                "#,
                );
                b.rust(
                    "disabled.rs",
                    r#"
                    pub fn function_under_cfg() {
                        println!("custom generated cfg option is disabled")
                    }
                "#,
                );
                b.rust(
                    "enabled.rs",
                    r#"
                    pub fn function_under_cfg() {
                        println!("custom generated cfg option is enabled")
                    }
                "#,
                );
            });
            b.rust(
                "build.rs",
                r#"
                fn main() {
                    println!("cargo:rustc-cfg=target_family=\"windows\"");
                }
            "#,
            );
        });
        let library = f.create_in(&library, &library_dir);
        let library_path = remote_path(&library.root);
        let project = f.build_project(|b| {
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
                    use foo::function_under_cfg;
                    fn main() {
                        function_under_cfg();
                              //^
                    }
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_file(".../src/enabled.rs"),
        );
    });
}

fn generated_environment_variables(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                    include!(concat!("foo/", env!("GENERATED_ENV_DIR"), "/hello.rs"));
                    fn main() {
                        hello();
                         //^
                    }
                "#,
                );
                b.dir("foo", |b| {
                    b.dir("bar", |b| {
                        b.rust(
                            "hello.rs",
                            r#"
                            fn hello() {
                                println!("Hello!");
                            }
                        "#,
                        );
                    });
                });
            });
            b.rust(
                "build.rs",
                r#"
                fn main() {
                    println!("cargo:rustc-env=GENERATED_ENV_DIR=bar");
                }
            "#,
            );
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_file(".../foo/bar/hello.rs"),
        );
    });
}

fn generated_environment_variables_2(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                    include!(concat!(env!("GENERATED_ENV_DIR"), "/hello.rs"));
                    fn main() {
                        println!("{}", message());
                                       //^
                    }
                "#,
                );
            });
            b.rust(
                "build.rs",
                r#"
                use std::env;
                use std::fs;
                use std::fs::File;
                use std::io::Write;
                use std::path::Path;

                fn main() {
                    let out_dir = env::var("OUT_DIR").unwrap();
                    let gen_dir = Path::new(&out_dir).join("gen");
                    if !gen_dir.exists() {
                        fs::create_dir(&gen_dir).unwrap();
                    }
                    let dest_path = gen_dir.join("hello.rs");
                    generate_file(&dest_path, b"
                        pub fn message() -> &'static str {
                            \"Hello, World!\"
                        }
                    ");
                    println!("cargo:rustc-env=GENERATED_ENV_DIR={}", gen_dir.display());
                }

                fn generate_file<P: AsRef<Path>>(path: P, text: &[u8]) {
                    let mut f = File::create(path).unwrap();
                    f.write_all(text).unwrap()
                }
            "#,
            );
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_file(".../gen/hello.rs"),
        );
    });
}

fn include_without_file_name_in_literal(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                    include!(env!("GENERATED_ENV_FILE"));
                    fn main() {
                        println!("{}", message());
                                       //^
                    }
                "#,
                );
            });
            b.rust(
                "build.rs",
                r#"
                use std::env;
                use std::fs;
                use std::fs::File;
                use std::io::Write;
                use std::path::Path;

                fn main() {
                    let out_dir = env::var("OUT_DIR").unwrap();
                    let gen_dir = Path::new(&out_dir).join("gen");
                    if !gen_dir.exists() {
                        fs::create_dir(&gen_dir).unwrap();
                    }
                    let dest_path = gen_dir.join("hello.rs");
                    generate_file(&dest_path, b"
                        pub fn message() -> &'static str {
                            \"Hello, World!\"
                        }
                    ");
                    println!("cargo:rustc-env=GENERATED_ENV_FILE={}", dest_path.display());
                }

                fn generate_file<P: AsRef<Path>>(path: P, text: &[u8]) {
                    let mut f = File::create(path).unwrap();
                    f.write_all(text).unwrap()
                }
            "#,
            );
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_file(".../gen/hello.rs"),
        );
    });
}

fn include_without_file_name_in_literal_2(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                    include!(concat!(env!("OUT_DIR"), "/hello", ".rs"));
                    fn main() {
                        println!("{}", message());
                                       //^
                    }
                "#,
                );
            });
            b.rust(
                "build.rs",
                r#"
                use std::env;
                use std::fs::File;
                use std::io::Write;
                use std::path::Path;

                fn main() {
                    let out_dir = env::var("OUT_DIR").unwrap();
                    let dest_path = Path::new(&out_dir).join("hello.rs");
                    let mut f = File::create(&dest_path).unwrap();

                    f.write_all(b"
                        pub fn message() -> &'static str {
                            \"Hello, World!\"
                        }",
                    ).unwrap();
                }
            "#,
            );
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_file(".../hello.rs"),
        );
    });
}

fn do_not_fail_on_compilation_error(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                    pub mod bar;
                    fn main() {
                        println!("{}", bar::message());
                                            //^
                    }
                "#,
                );
                b.rust(
                    "bar.rs",
                    r#"
                    pub fn message() -> String { } // compilation error
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_file(".../src/bar.rs"),
        );
    });
}

fn panic_in_workspace_build_script(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.dir("local_dep", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "local_dep"
                    version = "0.1.0"
                    authors = []
                "#,
                );
                b.rust("build.rs", BUILD_RS);
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                        include!(concat!(env!("OUT_DIR"), "/hello.rs"));
                    "#,
                    );
                });
            });
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []

                # Build dependency is used here to commit compilation order
                # and make cargo compile `local_dep` strictly before `build.rs`
                [build-dependencies]
                local_dep = { path = "local_dep" }
            "#,
            );
            b.rust(
                "build.rs",
                r#"
                fn main() {
                    panic!("Build script panic {}", local_dep::message());
                                                              //^
                }
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                    fn main() {}
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "build.rs",
            ResolveExpectation::to_file(".../hello.rs"),
        );
    });
}

fn custom_target_directory_location(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let custom_target_dir = local_path(&f.new_temp_dir());
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("src", |b| {
                b.rust("main.rs", MAIN_RS);
            });
            b.dir(".cargo", |b| {
                b.toml(
                    "config",
                    &format!(
                        r#"
                    [build]
                    target-dir = "{custom_target_dir}"
                "#
                    ),
                );
            });
            b.rust("build.rs", BUILD_RS);
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_file(".../hello.rs"),
        );
    });
}

fn workspace_with_package(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test-1"
                version = "0.1.0"
                authors = []

                [workspace]
                members = ["intellij-rust-test-2"]
            "#,
            );
            b.dir("src", |b| {
                b.rust("main.rs", "fn main() {}");
            });
            b.dir("intellij-rust-test-2", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "intellij-rust-test-2"
                    version = "0.1.0"
                    authors = []
                "#,
                );
                b.dir("src", |b| {
                    b.rust("main.rs", MAIN_RS);
                });
                b.rust("build.rs", BUILD_RS);
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "intellij-rust-test-2/src/main.rs",
            ResolveExpectation::to_file(".../hello.rs"),
        );
    });
}

fn generated_impl_block(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                    include!(concat!(env!("OUT_DIR"), "/hello.rs"));

                    fn main() {
                        Hello.hello();
                    }          //^
                "#,
                );
            });
            b.rust(
                "build.rs",
                r#"
                use std::{fs, path, env};

                fn main() {
                    let content = "\
                    pub struct Hello;
                    impl Hello {
                        pub fn hello(&self) {
                            println!(\"Hello!\");
                        }
                    }
                    ";

                    let out_dir = env::var_os("OUT_DIR").unwrap();
                    let path = path::Path::new(&out_dir).join("hello.rs");
                    fs::write(&path, content).unwrap();
                }
            "#,
            );
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsMethodCall",
            "src/main.rs",
            ResolveExpectation::to_file(".../hello.rs"),
        );
    });
}

fn crate_with_examples_only(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("examples", |b| {
                b.rust("foo.rs", MAIN_RS);
            });
            b.rust("build.rs", BUILD_RS);
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "examples/foo.rs",
            ResolveExpectation::to_file(".../hello.rs"),
        );
    });
}

fn include_large_generated_file(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.rust(
                "build.rs",
                r#"
                use std::env;
                use std::fs::File;
                use std::io::{Seek, Write};
                use std::path::Path;

                fn main() {
                    let out_dir = env::var("OUT_DIR").unwrap();
                    let dest_path = Path::new(&out_dir).join("hello.rs");
                    let mut f = File::create(&dest_path).unwrap();

                    let payload = b"
                        pub fn message() -> &'static str {
                            \"Hello, World!\"
                        }";
                    f.write_all(payload).unwrap();
                    let mut size = payload.len();
                    while size < 4 * 1024 * 1024 {
                        let garbage = b"// Some comments that should bloat the file size\n";
                        f.write_all(garbage).unwrap();
                        size += garbage.len();
                    }
                }
            "#,
            );
            b.dir("src", |b| {
                b.rust("main.rs", MAIN_RS);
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

fn include_large_generated_file_in_a_subdirectory(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.rust(
                "build.rs",
                r#"
                use std::env;
                use std::fs::{create_dir, File};
                use std::io::{Seek, Write};
                use std::path::Path;

                fn main() {
                    let out_dir = env::var("OUT_DIR").unwrap();
                    let dest_path = Path::new(&out_dir).join("foo").join("hello.rs");
                    create_dir(dest_path.parent().unwrap()).unwrap();
                    let mut f = File::create(&dest_path).unwrap();

                    let payload = b"
                        pub fn message() -> &'static str {
                            \"Hello, World!\"
                        }";
                    f.write_all(payload).unwrap();
                    let mut size = payload.len();
                    while size < 4 * 1024 * 1024 {
                        let garbage = b"// Some comments that should bloat the file size\n";
                        f.write_all(garbage).unwrap();
                        size += garbage.len();
                    }
                }
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                    include!(concat!(env!("OUT_DIR"), "/foo/hello.rs"));
                    fn main() {
                        println!("{}", message());
                                       //^
                    }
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

fn rustc_invoked_from_a_build_script_is_not_always_succeed_during_sync(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "intellij-rust-test"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.rust(
                "build.rs",
                r##"
                use std::env;
                use std::fs;
                use std::fs::File;
                use std::io::Write;
                use std::path::Path;
                use std::process::{Command, ExitStatus, Stdio};
                use std::str;

                const PROBE: &str = r#"
                    pub fn foo() { There is a syntax error here. }
                "#;

                fn main() {
                    match compile_probe() {
                        Some(status) if status.success() => panic!("The probe must not succeed"),
                        None => panic!("Unknown failure"),
                        _ => {}
                    }

                    let out_dir = env::var("OUT_DIR").unwrap();
                    let dest_path = Path::new(&out_dir).join("hello.rs");
                    let mut f = File::create(&dest_path).unwrap();

                    f.write_all(b"
                        pub fn message() -> &'static str {
                            \"Hello, World!\"
                        }",
                    ).unwrap();
                }

                fn compile_probe() -> Option<ExitStatus> {
                    let rustc = env::var_os("RUSTC")?;
                    let out_dir = env::var_os("OUT_DIR")?;
                    let probefile = Path::new(&out_dir).join("probe.rs");
                    fs::write(&probefile, PROBE).ok()?;

                    // Make sure to pick up Cargo rustc configuration.
                    let mut cmd = if let Some(wrapper) = env::var_os("RUSTC_WRAPPER") {
                        let mut cmd = Command::new(wrapper);
                        // The wrapper's first argument is supposed to be the path to rustc.
                        cmd.arg(rustc);
                        cmd
                    } else {
                        Command::new(rustc)
                    };

                    cmd.stderr(Stdio::null())
                        .arg("--crate-name=probe")
                        .arg("--crate-type=lib")
                        .arg("--emit=metadata")
                        .arg("--out-dir")
                        .arg(out_dir)
                        .arg(probefile);

                    if let Some(target) = env::var_os("TARGET") {
                        cmd.arg("--target").arg(target);
                    }

                    // If Cargo wants to set RUSTFLAGS, use that.
                    if let Ok(rustflags) = env::var("CARGO_ENCODED_RUSTFLAGS") {
                        if !rustflags.is_empty() {
                            for arg in rustflags.split('\x1f') {
                                cmd.arg(arg);
                            }
                        }
                    }

                    cmd.status().ok()
                }
            "##,
            );
            b.dir("src", |b| {
                b.rust("main.rs", MAIN_RS);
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
