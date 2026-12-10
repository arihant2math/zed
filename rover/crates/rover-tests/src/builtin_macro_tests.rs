//! Tests for the compiler built-in macros of modern standard libraries: `offset_of!`,
//! `cfg_select!` and `cfg!`.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    HighlightFlags, RsAnnotatorTestBase, RsInspectionsTestBase, RsMacroExpansionTestBase,
    RsRenameTestBase, RsResolveTestBase, RsTypificationTestBase,
};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn resolve() -> RsResolveTestBase {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn typification() -> RsTypificationTestBase {
    RsTypificationTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn expansion() -> RsMacroExpansionTestBase {
    RsMacroExpansionTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

#[test]
fn offset_of_resolves_container() {
    resolve().check_by_code(
        r#"
        struct Header { magic: u32, payload: Inner }
             //X
        struct Inner { len: usize }
        const OFF: usize = core::mem::offset_of!(Header, payload.len);
                                               //^
    "#,
    );
}

#[test]
fn offset_of_resolves_field() {
    resolve().check_by_code(
        r#"
        struct Header { magic: u32, payload: Inner }
                                  //X
        struct Inner { len: usize }
        const OFF: usize = core::mem::offset_of!(Header, payload.len);
                                                       //^
    "#,
    );
}

#[test]
fn offset_of_resolves_nested_field() {
    resolve().check_by_code(
        r#"
        struct Header { magic: u32, payload: Inner }
        struct Inner { len: usize }
                     //X
        const OFF: usize = core::mem::offset_of!(Header, payload.len);
                                                               //^
    "#,
    );
}

#[test]
fn offset_of_resolves_field_of_imported_macro() {
    resolve().check_by_code(
        r#"
        use std::mem::offset_of;
        struct Pair<T> { first: T, second: (u8, T) }
                                 //X
        fn f() -> usize { offset_of!(Pair<u64>, second.1,) }
                                              //^
    "#,
    );
}

#[test]
fn offset_of_resolves_field_of_generic_container() {
    resolve().check_by_code(
        r#"
        use std::mem::offset_of;
        struct Wrapper<T> { value: T }
                          //X
        fn f<T>() -> usize { offset_of!(Wrapper<T>, value) }
                                                  //^
    "#,
    );
}

#[test]
fn offset_of_has_type_usize() {
    typification().test_expr(
        r#"
        struct Header { magic: u32, payload: Inner }
        struct Inner { len: usize }
        fn main() {
            let off = core::mem::offset_of!(Header, payload.len);
            off;
          //^ usize
        }
    "#,
    );
}

#[test]
fn offset_of_of_tuple_field_has_type_usize() {
    typification().test_expr(
        r#"
        struct Pair(u8, u32);
        fn main() {
            let off = std::mem::offset_of!(Pair, 1);
            off;
          //^ usize
        }
    "#,
    );
}

#[test]
fn offset_of_has_no_unresolved_references() {
    RsInspectionsTestBase::with_inspection("RsUnresolvedReferenceInspection")
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .check_by_text(
            r#"
        use std::mem::offset_of;
        struct Header { magic: u32, payload: Inner }
        struct Inner { len: usize, data: [u8; 4] }
        const OFF: usize = core::mem::offset_of!(Header, payload.len);
        fn f() -> usize { offset_of!(Header, magic) + offset_of!(Inner, data) }
    "#,
        );
}

#[test]
fn offset_of_missing_field_is_unresolved() {
    resolve().check_by_code(
        r#"
        struct Pair(u8, u16);
        const OFF: usize = core::mem::offset_of!(Pair, missing);
                                                     //^ unresolved
    "#,
    );
}

#[test]
fn offset_of_field_rename() {
    RsRenameTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .do_test(
            "size",
            r#"
            struct Header { magic: u32, payload: Inner }
            struct Inner { /*caret*/len: usize }
            const OFF: usize = core::mem::offset_of!(Header, payload.len);
        "#,
            r#"
            struct Header { magic: u32, payload: Inner }
            struct Inner { size: usize }
            const OFF: usize = core::mem::offset_of!(Header, payload.size);
        "#,
        );
}

#[test]
fn cfg_select_expands_first_matching_arm() {
    expansion().do_test(
        r#"
        cfg_select! {
            windows => { fn platform() -> u8 { 2 } }
            unix => { fn platform() -> u8 { 1 } }
            _ => { fn platform() -> u8 { 0 } }
        }
    "#,
        &[("fn platform() -> u8 { 1 }", None)],
    );
}

#[test]
fn cfg_select_selects_wildcard() {
    expansion().do_test(
        r#"
        cfg_select! {
            windows => { fn platform() -> u8 { 2 } }
            _ => { fn platform() -> u8 { 0 } }
        }
    "#,
        &[("fn platform() -> u8 { 0 }", None)],
    );
}

#[test]
fn cfg_select_item_resolves_to_selected_arm() {
    let mut resolve = resolve();
    resolve.base = resolve.base.follow_macro_expansions();
    resolve.check_by_code(
        r#"
        cfg_select! {
            unix => { fn platform() -> u8 { 1 } }
                        //X
            _ => { fn platform() -> u8 { 0 } }
        }
        fn main() { platform(); }
                  //^
    "#,
    );
}

#[test]
fn cfg_select_dims_inactive_arms() {
    RsAnnotatorTestBase::with_annotators(&["RsCfgDisabledCodeAnnotator"])
        .register_color_severities()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .check_by_text_with(
            r#"
        cfg_select! {
            <CFG_DISABLED_CODE descr="Conditionally disabled code">windows => { fn platform() -> u8 { 2 } }</CFG_DISABLED_CODE>
            unix => { fn platform() -> u8 { 1 } }
            <CFG_DISABLED_CODE descr="Conditionally disabled code">_ => { fn platform() -> u8 { 0 } }</CFG_DISABLED_CODE>
        }
        fn main() {
            let _ = cfg_select! {
                <CFG_DISABLED_CODE descr="Conditionally disabled code">target_os = "macos" => 1,</CFG_DISABLED_CODE>
                any(target_os = "linux", windows) => 2,
                <CFG_DISABLED_CODE descr="Conditionally disabled code">_ => 3,</CFG_DISABLED_CODE>
            };
        }
    "#,
            HighlightFlags::ERRORS,
        );
}

#[test]
fn cfg_macro_has_type_bool() {
    typification().test_expr(
        r#"
        fn main() {
            let linux = cfg!(target_os = "linux");
            linux;
          //^ bool
        }
    "#,
    );
}

#[test]
fn cfg_macro_evaluates_to_true() {
    typification().test_expr(
        r#"
        struct Flag<const B: bool>;
        fn main() {
            let flag = Flag::<{ cfg!(target_os = "linux") }>;
            flag;
          //^ Flag<true>
        }
    "#,
    );
}

#[test]
fn cfg_macro_evaluates_to_false() {
    typification().test_expr(
        r#"
        struct Flag<const B: bool>;
        const WINDOWS: bool = cfg!(all(unix, windows));
        fn main() {
            let flag = Flag::<WINDOWS>;
            flag;
          //^ Flag<false>
        }
    "#,
    );
}

#[test]
fn cfg_macro_expands_to_boolean_literal() {
    expansion().do_test(
        r#"
        fn main() {
            let linux = cfg!(target_os = "linux");
            let windows = cfg!(windows);
        }
    "#,
        &[("true", None), ("false", None)],
    );
}

#[test]
fn cfg_macro_uses_crate_cfg_options() {
    RsTypificationTestBase::new()
        .hooks(engine())
        .cfg_options(&["intellij_rust"])
        .test_expr(
            r#"
        #[rustc_builtin_macro]
        macro_rules! cfg { ($($cfg:tt)*) => {}; }
        struct Flag<const B: bool>;
        fn main() {
            let flag = Flag::<{ cfg!(all(intellij_rust, not(windows))) }>;
            flag;
          //^ Flag<true>
        }
    "#,
        );
}

#[test]
fn cfg_select_expression_has_type_of_selected_arm() {
    typification().test_expr(
        r#"
        fn main() {
            let value = cfg_select! {
                windows => 1u16,
                unix => { 2u8 }
                _ => 3u32,
            };
            value;
          //^ u8
        }
    "#,
    );
}

#[test]
fn cfg_macro_condition_is_not_constant() {
    RsInspectionsTestBase::with_inspection("RsConstantConditionIfInspection")
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .check_by_text(
            r#"
        fn main() {
            if cfg!(unix) { return; }
            if cfg!(windows) && true { return; }
        }
    "#,
        );
}
