//! Tests of the formatting defaults shared with rustfmt: rustfmt formats whole files, the
//! built-in formatter formats ranges and keeps `#[rustfmt::skip]` items and macro arguments
//! as written.

use std::sync::Arc;

use rover_base::notifications::RecordingNotificationSink;
use rover_base::openapiext::set_unit_test_mode;
use rover_base::text::{TextRange, TextSize};
use rover_cargo::project::settings::RustfmtProjectSettingsService;
use rover_ide::formatter::{
    AsyncDocumentFormattingService, FormattingReason, FormattingServiceFeature,
    RustfmtFormattingService,
};
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::util::trim_indent;

use crate::engine::RoverEngine;

fn base() -> RsTestBase {
    set_unit_test_mode(true);
    RsTestBase::new().hooks(Arc::new(RoverEngine::new()))
}

/// Reformats `before` (only `range` of it, if given) with the built-in formatter.
fn check_reformat(before: &str, after: &str, range: Option<&str>) {
    let before = trim_indent(before);
    let after = trim_indent(after);
    base().run(|fixture| {
        let range = range.map(|it| {
            let start = before.find(it).expect("no such range");
            TextRange::at(TextSize::try_from(start).unwrap(), TextSize::of(it))
        });
        fixture.inline_main(&before);
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| expect_hook(hooks.reformat(db, editor, range)));
        fixture.check_result(&after);
    });
}

#[test]
fn rustfmt_formats_whole_files_by_default() {
    assert!(RustfmtProjectSettingsService::default().use_rustfmt());
    base().run(|fixture| {
        fixture.inline_main("fn main() {}");
        let db = fixture.db();
        db.register_service(Arc::new(RustfmtProjectSettingsService::default()));
        let service = RustfmtFormattingService::new(Arc::new(RecordingNotificationSink::default()));
        let file = fixture.file_id();
        assert!(service.can_format(db, file, FormattingReason::ReformatCode));
        assert!(!service.can_format(db, file, FormattingReason::Implicit));
        assert!(
            !service
                .features()
                .contains(&FormattingServiceFeature::FormatFragments),
            "ranges are formatted by the built-in formatter"
        );
    });
}

#[test]
fn skipped_item_keeps_its_whitespace() {
    check_reformat(
        r#"
        #[rustfmt::skip]
        const MATRIX: [i32; 4] = [
            1, 0,
            0, 1,
        ];
        const  IDENTITY :[i32;4]=[1, 0,
         0, 1];
        "#,
        r#"
        #[rustfmt::skip]
        const MATRIX: [i32; 4] = [
            1, 0,
            0, 1,
        ];
        const IDENTITY: [i32; 4] = [1, 0,
            0, 1];
        "#,
        None,
    );
}

#[test]
fn skipped_function_keeps_its_punctuation() {
    check_reformat(
        r#"
        #[rustfmt::skip]
        fn main() {
            let one   = 1;
            let three = 3;
            match one { _ => { 1 }, }
            loop { break }
            S { a: 1, b: 2
            };
        }
        "#,
        r#"
        #[rustfmt::skip]
        fn main() {
            let one   = 1;
            let three = 3;
            match one { _ => { 1 }, }
            loop { break }
            S { a: 1, b: 2
            };
        }
        "#,
        None,
    );
}

#[test]
fn skipped_statements_fields_and_modules() {
    check_reformat(
        r#"
        struct S {
            #[rustfmt::skip]
            a :  i32,
            b :  i32
        }
        fn main() {
            #[rustfmt::skip]
            let x = [
                1, 0,
              0, 1,
            ];
            let  y=[1,0];
        }
        mod m {
            #![rustfmt::skip]
            fn  f ( ) {}
        }
        #[cfg_attr(all(), rustfmt::skip)]
        fn  g ( ) {}
        #[rustfmt::skip::macros(foo)]
        fn  h ( ) {}
        "#,
        r#"
        struct S {
            #[rustfmt::skip]
            a :  i32,
            b: i32,
        }

        fn main() {
            #[rustfmt::skip]
            let x = [
                1, 0,
              0, 1,
            ];
            let y = [1, 0];
        }

        mod m {
            #![rustfmt::skip]
            fn  f ( ) {}
        }

        #[cfg_attr(all(), rustfmt::skip)]
        fn  g ( ) {}

        #[rustfmt::skip::macros(foo)]
        fn h() {}
        "#,
        None,
    );
}

#[test]
fn skipped_file() {
    check_reformat(
        r#"
        #![rustfmt::skip]
        fn  main ( ) {
        let x=1;
        }
        "#,
        r#"
        #![rustfmt::skip]
        fn  main ( ) {
        let x=1;
        }
        "#,
        None,
    );
}

#[test]
fn range_formatting_keeps_skipped_items() {
    check_reformat(
        r#"
        #[rustfmt::skip]
        const MATRIX: [i32; 4] = [
            1, 0,
            0, 1,
        ];
        const  OTHER:i32=1;
        "#,
        r#"
        #[rustfmt::skip]
        const MATRIX: [i32; 4] = [
            1, 0,
            0, 1,
        ];
        const OTHER: i32 = 1;
        "#,
        Some(
            "#[rustfmt::skip]\nconst MATRIX: [i32; 4] = [\n    1, 0,\n    0, 1,\n];\nconst  OTHER:i32=1;",
        ),
    );
}

#[test]
fn macro_arguments_and_closures_keep_their_syntax() {
    check_reformat(
        r#"
        fn main() -> i32 {
            dbg!(return 1);
            vec![return 2];
            foo(return 3);
            let f = || return 4;
            loop { break }
            return 5
        }
        "#,
        r#"
        fn main() -> i32 {
            dbg!(return 1);
            vec![return 2];
            foo(return 3);
            let f = || return 4;
            loop { break; }
            return 5;
        }
        "#,
        None,
    );
}

#[test]
fn macro_rules_bodies_keep_their_syntax() {
    check_reformat(
        r#"
        macro_rules! expr {
            (no_semi) => {
                return true
            };
            (semi) => {
                return false;
            };
        }
        "#,
        r#"
        macro_rules! expr {
            (no_semi) => {
                return true
            };
            (semi) => {
                return false;
            };
        }
        "#,
        None,
    );
}
