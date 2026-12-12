use rover_base::experiments::RsExperiments;
use rover_cargo::project::workspace::Edition;
use smol_str::SmolStr;

use super::*;
use crate::descriptors::ProjectDescriptor;
use crate::golden::GoldenDir;
use crate::hooks::{MacroExpansionScope, UnwiredEngine};
use crate::util::intellij_testdata_dir;

fn runner() -> CorpusRunner {
    CorpusRunner::new(Arc::new(UnwiredEngine))
}

#[test]
fn parse_resolve_corpus_file() {
    let file =
        CorpusFile::load_kotlin("src/test/kotlin/org/rust/lang/core/resolve/RsResolveTest.kt");
    assert_eq!(file.class, "RsResolveTest");
    assert_eq!(file.base_classes[0], "RsResolveTestBase");
    assert!(file.methods.len() > 100, "{}", file.methods.len());
    let method = file
        .methods
        .iter()
        .find(|it| it.name == "test function argument")
        .unwrap();
    assert!(method.fully_literal);
    let call = &method.calls[0];
    assert_eq!(call.callee, "checkByCode");
    assert!(call.string(0).unwrap().contains("//X"));
    // Without the engine the resolve hook is missing, which is reported as unsupported.
    assert_eq!(
        runner().run_method(&file, method),
        Outcome::Unsupported("engine hook `resolve_at` is not wired".to_owned())
    );
}

#[test]
fn annotations_become_config() {
    let file =
        CorpusFile::load_kotlin("src/test/kotlin/org/rust/lang/core/resolve/RsResolveTest.kt");
    let with_edition = file
        .methods
        .iter()
        .find(|method| method.annotations.iter().any(|it| it.name == "MockEdition"));
    if let Some(method) = with_edition {
        let (config, _) = test_config(&file, method, &UnwiredEngine).unwrap();
        assert!(config.edition.is_some());
    }
    let method = TestMethod {
            name: "test x".to_owned(),
            annotations: serde_json::from_str(
                r#"[
                    {"name": "ProjectDescriptor", "args": [{"kind": "symbol", "name": "WithStdlibRustProjectDescriptor::class"}]},
                    {"name": "MockEdition", "args": [{"kind": "symbol", "name": "Edition.EDITION_2015"}]},
                    {"name": "MockAdditionalCfgOptions", "args": [{"kind": "string", "value": "intellij_rust"}]},
                    {"name": "WithExperimentalFeatures", "args": [{"kind": "symbol", "name": "RsExperiments.EVALUATE_BUILD_SCRIPTS"}]},
                    {"name": "WithoutExperimentalFeatures", "args": [{"kind": "symbol", "name": "PROC_MACROS"}]},
                    {"name": "MinRustcVersion", "args": [{"kind": "string", "value": "1.53.0"}]},
                    {"name": "WithDumbMode"},
                    {"name": "WithExcludedPath", "args": [{"kind": "string", "value": "crate::Foo"}, {"kind": "named", "name": "onlyMethods", "value": {"kind": "literal", "value": true}}]},
                    {"name": "SkipTestWrapping"},
                    {"name": "BothEditions"},
                    {"name": "WithDisabledMacroExpansion"},
                    {"name": "ExpandMacros", "args": [{"kind": "symbol", "name": "MacroExpansionScope.ALL"}, {"kind": "string", "value": "std"}]}
                ]"#,
            )
            .unwrap(),
            calls: Vec::new(),
            fully_literal: true,
            body: None,
        };
    let file = CorpusFile {
        class_annotations: vec![Annotation {
            name: "MockEdition".to_owned(),
            args: vec![Arg::Symbol {
                name: "Edition.EDITION_2018".to_owned(),
            }],
        }],
        ..file
    };
    let (config, expectation) = test_config(&file, &method, &UnwiredEngine).unwrap();
    assert_eq!(expectation, Expectation::Success);
    assert_eq!(config.descriptor, ProjectDescriptor::WithStdlib);
    assert_eq!(config.edition, Some(Edition::Edition2015));
    assert_eq!(config.cfg_options, ["intellij_rust"]);
    assert_eq!(
        config.experimental_features,
        [
            (SmolStr::new(RsExperiments::EVALUATE_BUILD_SCRIPTS), true),
            (SmolStr::new(RsExperiments::PROC_MACROS), false)
        ]
    );
    assert!(config.min_rustc_version.is_some());
    assert_eq!(config.dumb_mode, Some(true));
    assert_eq!(config.excluded_paths.len(), 1);
    assert_eq!(config.skip_test_wrapping, Some(Vec::new()));
    assert!(config.both_editions);
    assert!(config.disabled_macro_expansion);
    assert_eq!(
        config.expand_macros,
        Some((MacroExpansionScope::All, "std".to_owned()))
    );

    assert!(!config.follow_macro_expansions);

    let with_properties = CorpusFile {
        properties: vec![
            "override val followMacroExpansions: Boolean\n        get() = true".to_owned(),
            "override val followMacroExpansionsLater: Boolean get() = false".to_owned(),
        ],
        ..file.clone()
    };
    assert_eq!(
        with_properties.overridden_boolean_property("followMacroExpansionsLater"),
        Some(false)
    );
    assert_eq!(
        with_properties.overridden_boolean_property("dataPath"),
        None
    );
    let (config, _) = test_config(&with_properties, &method, &UnwiredEngine).unwrap();
    assert!(config.follow_macro_expansions);

    let unknown_testmark = TestMethod {
            annotations: serde_json::from_str(
                r#"[{"name": "CheckTestmarkHit", "args": [{"kind": "symbol", "name": "Marks.Foo::class"}]}]"#,
            )
            .unwrap(),
            ..method
        };
    assert_eq!(
        test_config(&file, &unknown_testmark, &UnwiredEngine).unwrap_err(),
        Unsupported::new("testmark `Marks.Foo` is not registered")
    );
}

#[test]
fn parser_corpus_runs_from_golden_files() {
    let path = intellij_testdata_dir()
        .join("src/test/kotlin/org/rust/lang/core/parser/RsCompleteParsingTestCase.json");
    if !path.exists() || !GoldenDir::new(crate::golden::dirs::PARSER_COMPLETE).exists() {
        eprintln!("parser corpus or fixtures not found, skipping");
        return;
    }
    let file = CorpusFile::load(&path);
    let report = runner().run_file(&file);
    let passed = report.count(|it| *it == Outcome::Passed);
    assert!(passed > 50, "{}", report.summary());
    // `trait_aliases` is known to be out of date upstream.
    let failures: Vec<_> = report
        .failures()
        .filter(|it| it.method != "test trait aliases")
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn whole_corpus_parses() {
    let files = corpus_files();
    assert!(files.len() > 700, "{}", files.len());
    let mut methods = 0;
    let mut literal = 0;
    for path in &files {
        let file = CorpusFile::load(path);
        methods += file.methods.len();
        literal += file.methods.iter().filter(|it| it.fully_literal).count();
    }
    assert!(methods > 11_000, "{methods}");
    assert!(literal > 10_000, "{literal}");
}

#[test]
fn base_args_through_abstract_classes() {
    let tests = corpus_subclasses_with_base_args("RsPostfixTemplateTest");
    let expected = [
        ("LetPostfixTemplateTest", "LetPostfixTemplate"),
        ("ForPostFixTemplateTest", "IterPostfixTemplate"),
        ("SublistPostfixTemplateTest", "SlicePostfixTemplate"),
    ];
    for (class, template) in expected {
        let (_, args) = tests
            .iter()
            .find(|(test, _)| test.class == class)
            .unwrap_or_else(|| panic!("no `{class}`"));
        assert_eq!(args.first().and_then(Arg::symbol_name), Some(template));
    }
    let kinds = tests.iter().map(|(test, _)| test.kind.as_deref());
    assert!(kinds.into_iter().all(|kind| kind == Some("class")));
}

#[test]
fn non_literal_and_unknown_drivers() {
    let file = CorpusFile {
        file: "X.kt".to_owned(),
        package: "x".to_owned(),
        class: "XTest".to_owned(),
        kind: None,
        base_classes: vec!["RsTestBase".to_owned()],
        base_class_args: Vec::new(),
        class_annotations: Vec::new(),
        methods: Vec::new(),
        helpers: Vec::new(),
        properties: Vec::new(),
    };
    let method = TestMethod {
        name: "test a".to_owned(),
        annotations: Vec::new(),
        calls: vec![Call {
            callee: "doMagic".to_owned(),
            args: Vec::new(),
            defined_in: None,
            type_args: Vec::new(),
        }],
        fully_literal: true,
        body: None,
    };
    assert_eq!(
        runner().run_method(&file, &method),
        Outcome::Unsupported("no driver for `XTest.doMagic`".to_owned())
    );
    let non_literal = TestMethod {
        fully_literal: false,
        ..method
    };
    assert_eq!(
        runner().run_method(&file, &non_literal),
        Outcome::NonLiteral
    );
}

#[test]
fn hand_ported_methods_and_class_skip_reasons() {
    let file = CorpusFile {
        file: "X.kt".to_owned(),
        package: "x".to_owned(),
        class: "XTest".to_owned(),
        kind: None,
        base_classes: vec!["XTestBase".to_owned(), "RsTestBase".to_owned()],
        base_class_args: Vec::new(),
        class_annotations: Vec::new(),
        methods: Vec::new(),
        helpers: Vec::new(),
        properties: Vec::new(),
    };
    let method = |name: &str| TestMethod {
        name: name.to_owned(),
        annotations: Vec::new(),
        calls: Vec::new(),
        fully_literal: false,
        body: None,
    };
    let mut runner = runner();
    runner.register_method("XTest", "test passes", |ctx| {
        assert_eq!(ctx.base().name(), Some("test passes"));
        Ok(())
    });
    runner.register_method("XTest", "test fails", |_| panic!("boom"));
    assert_eq!(
        runner.run_method(&file, &method("test passes")),
        Outcome::Passed
    );
    assert!(matches!(
        runner.run_method(&file, &method("test fails")),
        Outcome::Failed(_) | Outcome::Panicked(_)
    ));
    runner.register_skip_reason("XTestBase", |base| {
        (base.name() == Some("test passes")).then(|| "no helper".to_owned())
    });
    assert_eq!(
        runner.run_method(&file, &method("test passes")),
        Outcome::Skipped("no helper".to_owned())
    );
    assert!(matches!(
        runner.run_method(&file, &method("test fails")),
        Outcome::Failed(_) | Outcome::Panicked(_)
    ));
}
