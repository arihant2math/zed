//! Regression tests for outer attributes on the fields of struct patterns
//! (`let S { a, #[cfg(..)] b } = ..;`): cfg-disabled fields are invisible to the struct pattern
//! checks, binding resolution and type inference.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    HighlightFlags, RsAnnotatorTestBase, RsInspectionsTestBase, RsResolveTestBase,
    RsTypificationTestBase,
};

use crate::engine::RoverEngine;

const CFG: &[&str] = &["intellij_rust"];

fn annotator(name: &str) -> RsAnnotatorTestBase {
    set_unit_test_mode(true);
    RsAnnotatorTestBase::with_annotators(&[name])
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
        .cfg_options(CFG)
}

fn inspection(name: &str) -> RsInspectionsTestBase {
    set_unit_test_mode(true);
    RsInspectionsTestBase::with_inspection(name)
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
        .cfg_options(CFG)
}

fn resolve() -> RsResolveTestBase {
    set_unit_test_mode(true);
    RsResolveTestBase::new()
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::Default)
        .cfg_options(CFG)
}

fn typification() -> RsTypificationTestBase {
    set_unit_test_mode(true);
    RsTypificationTestBase::new()
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
        .cfg_options(CFG)
}

const SETTINGS: &str = r#"
    struct Settings {
        home: u32,
        #[cfg(intellij_rust)]
        cache_dir: u32,
        #[cfg(not(intellij_rust))]
        app_data: u32,
    }
"#;

#[test]
fn cfg_fields_of_struct_pattern_have_no_errors() {
    annotator("RsErrorAnnotator").check_by_text(&format!(
        r#"{SETTINGS}
        fn total(settings: &Settings) -> u32 {{
            let Settings {{
                home,
                #[cfg(intellij_rust)]
                cache_dir,
                #[cfg(not(intellij_rust))]
                app_data,
            }} = settings;
            match settings {{
                Settings {{ #[cfg(intellij_rust)] cache_dir: dir, #[allow(unused)] home, .. }} => *dir + *home,
            }}
        }}
        "#
    ));
}

#[test]
fn cfg_disabled_field_of_struct_pattern_does_not_count() {
    annotator("RsErrorAnnotator").check_by_text(&format!(
        r#"{SETTINGS}
        fn f(settings: Settings) {{
            let <error descr="Struct pattern does not mention field `cache_dir` [E0027]">Settings {{
                home,
                #[cfg(not(intellij_rust))]
                cache_dir,
            }}</error> = settings;
            let Settings {{
                home,
                #[cfg(intellij_rust)]
                cache_dir,
                #[cfg(not(intellij_rust))]
                cache_dir: _,
            }} = settings;
        }}
        "#
    ));
}

#[test]
fn cfg_disabled_field_of_struct_pattern_is_highlighted() {
    annotator("RsCfgDisabledCodeAnnotator")
        .register_color_severities()
        .check_by_text_with(
            r#"
        struct S { a: u32, b: u32 }
        fn f(s: S) {
            let S { a, <CFG_DISABLED_CODE descr="Conditionally disabled code">#[cfg(not(intellij_rust))]
                b</CFG_DISABLED_CODE>, .. } = s;
        }
        "#,
            HighlightFlags::ERRORS,
        );
}

#[test]
fn cfg_disabled_binding_is_not_unused() {
    inspection("RsLivenessInspection").check_by_text(&format!(
        r#"{SETTINGS}
        fn total(settings: &Settings) -> u32 {{
            let Settings {{
                home,
                #[cfg(intellij_rust)]
                cache_dir,
                #[cfg(not(intellij_rust))]
                app_data,
            }} = settings;
            home + cache_dir
        }}
        "#
    ));
}

#[test]
fn binding_of_cfg_disabled_field_is_invisible() {
    resolve().check_by_code(
        r#"
        struct S { x: u32, y: u32 }
        fn f(s: S) {
            let x = 1;
              //X
            let S { #[cfg(not(intellij_rust))] x, .. } = s;
            x;
          //^
        }
    "#,
    );
}

#[test]
fn binding_of_cfg_enabled_field_resolves() {
    resolve().check_by_code(
        r#"
        struct S { x: u32, y: u32 }
        fn f(s: S) {
            let x = 1;
            let S { #[cfg(intellij_rust)] x, .. } = s;
                                        //X
            x;
          //^
        }
    "#,
    );
}

#[test]
fn type_of_binding_of_cfg_enabled_field() {
    typification().test_expr(
        r#"
        struct S { x: u8, #[cfg(intellij_rust)] y: u16 }
        fn f(s: S) {
            let S { x, #[cfg(intellij_rust)] y } = s;
            y;
          //^ u16
        }
    "#,
    );
}

#[test]
fn type_of_shadowed_binding_of_cfg_disabled_field() {
    typification().test_expr(
        r#"
        struct S { x: u8, y: u16 }
        fn f(s: S) {
            let x = "";
            let S { #[cfg(not(intellij_rust))] x, .. } = s;
            x;
          //^ &str
        }
    "#,
    );
}
