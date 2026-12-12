//! The test configuration of a corpus method, from its annotations and those inherited from its
//! base classes.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::LazyLock;

use rover_base::experiments::RsExperiments;
use rover_cargo::project::workspace::Edition;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::descriptors::ProjectDescriptor;
use crate::fixture::{RsTestBase, TestConfig, parse_sem_ver};
use crate::hooks::{MacroExpansionScope, TestEngineHooks};
use crate::json_runner::{Annotation, Arg, CorpusFile, TestMethod, Unsupported, corpus_files};
use crate::test_wrapping::TestWrapping;

/// The experimental feature id of an `RsExperiments` constant name.
pub fn experiment_id(name: &str) -> Option<&'static str> {
    let name = name.rsplit('.').next().unwrap_or(name);
    Some(match name {
        "BUILD_TOOL_WINDOW" => RsExperiments::BUILD_TOOL_WINDOW,
        "EVALUATE_BUILD_SCRIPTS" => RsExperiments::EVALUATE_BUILD_SCRIPTS,
        "CARGO_FEATURES_SETTINGS_GUTTER" => RsExperiments::CARGO_FEATURES_SETTINGS_GUTTER,
        "PROC_MACROS" => RsExperiments::PROC_MACROS,
        "FN_LIKE_PROC_MACROS" => RsExperiments::FN_LIKE_PROC_MACROS,
        "DERIVE_PROC_MACROS" => RsExperiments::DERIVE_PROC_MACROS,
        "ATTR_PROC_MACROS" => RsExperiments::ATTR_PROC_MACROS,
        "FETCH_ACTUAL_STDLIB_METADATA" => RsExperiments::FETCH_ACTUAL_STDLIB_METADATA,
        "CRATES_LOCAL_INDEX" => RsExperiments::CRATES_LOCAL_INDEX,
        "WSL_TOOLCHAIN" => RsExperiments::WSL_TOOLCHAIN,
        "EMULATE_TERMINAL" => RsExperiments::EMULATE_TERMINAL,
        "INTENTIONS_IN_FN_LIKE_MACROS" => RsExperiments::INTENTIONS_IN_FN_LIKE_MACROS,
        "SSR" => RsExperiments::SSR,
        "SOURCE_BASED_COVERAGE" => RsExperiments::SOURCE_BASED_COVERAGE,
        "MIR_MOVE_ANALYSIS" => RsExperiments::MIR_MOVE_ANALYSIS,
        "MIR_BORROW_CHECK" => RsExperiments::MIR_BORROW_CHECK,
        _ => return None,
    })
}

fn edition_from_symbol(name: &str) -> Option<Edition> {
    match name.rsplit('.').next()? {
        "EDITION_2015" => Some(Edition::Edition2015),
        "EDITION_2018" => Some(Edition::Edition2018),
        "EDITION_2021" => Some(Edition::Edition2021),
        "EDITION_2024" => Some(Edition::Edition2024),
        _ => None,
    }
}

fn experiment_ids(args: &[Arg]) -> Result<Vec<&'static str>, Unsupported> {
    args.iter()
        .map(|arg| {
            let name = match arg {
                Arg::Symbol { name } => name.as_str(),
                Arg::String { value } => value.as_str(),
                _ => {
                    return Err(Unsupported::new(format!(
                        "unknown feature argument {arg:?}"
                    )));
                }
            };
            experiment_id(name)
                .or_else(|| RsExperiments::feature(name).map(|it| it.id))
                .ok_or_else(|| Unsupported::new(format!("unknown experimental feature `{name}`")))
        })
        .collect()
}

/// What a test method expects of its body, from `@Test(expected = ...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Expectation {
    #[default]
    Success,
    Failure,
}

/// The test annotations declared `@Inherited`, which `Class.getAnnotation` also finds on the
/// superclasses of a test class.
const INHERITED_ANNOTATIONS: &[&str] = &[
    "BothEditions",
    "MockAdditionalCfgOptions",
    "MockCargoFeatures",
    "ProjectDescriptor",
    "SkipTestWrapping",
    "WithDumbMode",
    "WithEnabledInspections",
    "WithExperimentalFeatures",
    "WithoutExperimentalFeatures",
];

/// The corpus files by file name without extension, which is the name of the class they declare.
fn corpus_files_by_stem() -> &'static FxHashMap<String, PathBuf> {
    static FILES: LazyLock<FxHashMap<String, PathBuf>> = LazyLock::new(|| {
        corpus_files()
            .into_iter()
            .filter_map(|path| Some((path.file_stem()?.to_str()?.to_owned(), path)))
            .collect()
    });
    &FILES
}

/// The `@Inherited` annotations of the superclasses of `file`, farthest ancestor first, so that
/// later annotations of the same kind override earlier ones.
fn inherited_annotations(file: &CorpusFile) -> Vec<Annotation> {
    file.base_classes
        .iter()
        .rev()
        .filter_map(|class| {
            let base = CorpusFile::load(corpus_files_by_stem().get(class)?);
            (base.class == *class).then_some(base)
        })
        .flat_map(|base| base.class_annotations)
        .filter(|it| INHERITED_ANNOTATIONS.contains(&it.name.as_str()))
        .collect()
}

/// Turns the class and method annotations into a configuration. Method annotations take
/// precedence over class annotations of the same kind, and those over the `@Inherited`
/// annotations of superclasses, like `findAnnotationInstance`.
pub fn test_config(
    file: &CorpusFile,
    method: &TestMethod,
    hooks: &dyn TestEngineHooks,
) -> Result<(TestConfig, Expectation), Unsupported> {
    let inherited = inherited_annotations(file);
    let mut by_name: BTreeMap<&str, &Annotation> = BTreeMap::new();
    for annotation in inherited
        .iter()
        .chain(&file.class_annotations)
        .chain(&method.annotations)
    {
        by_name.insert(annotation.name.as_str(), annotation);
    }
    let mut config = TestConfig {
        follow_macro_expansions: file
            .overridden_boolean_property("followMacroExpansions")
            .unwrap_or(false),
        ..TestConfig::default()
    };
    let mut expectation = Expectation::Success;
    for (name, annotation) in by_name {
        let args = &annotation.args;
        let strings = || {
            args.iter()
                .filter_map(Arg::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let first_symbol = || args.first().and_then(Arg::symbol_name);
        match name {
            "ProjectDescriptor" => {
                let descriptor = first_symbol()
                    .and_then(ProjectDescriptor::from_kotlin_name)
                    .ok_or_else(|| Unsupported::new(format!("unknown descriptor {args:?}")))?;
                config.descriptor = descriptor;
            }
            "MockEdition" => {
                let edition = match args.first() {
                    Some(Arg::Symbol { name }) => edition_from_symbol(name),
                    _ => None,
                };
                config.edition = Some(
                    edition.ok_or_else(|| Unsupported::new(format!("unknown edition {args:?}")))?,
                );
            }
            "BothEditions" => config.both_editions = true,
            "MockAdditionalCfgOptions" => config.cfg_options = strings(),
            "MockCargoFeatures" => config.cargo_features = strings(),
            "WithExperimentalFeatures" => config.experimental_features.extend(
                experiment_ids(args)?
                    .into_iter()
                    .map(|it| (SmolStr::new(it), true)),
            ),
            "WithoutExperimentalFeatures" => config.experimental_features.extend(
                experiment_ids(args)?
                    .into_iter()
                    .map(|it| (SmolStr::new(it), false)),
            ),
            "MockRustcVersion" => config.mock_rustc_version = strings().into_iter().next(),
            "MinRustcVersion" => {
                config.min_rustc_version = strings().first().map(|it| parse_sem_ver(it))
            }
            "MaxRustcVersion" => {
                config.max_rustc_version = strings().first().map(|it| parse_sem_ver(it))
            }
            "SkipTestWrapping" => {
                config.skip_test_wrapping = Some(
                    args.iter()
                        .filter_map(Arg::symbol_name)
                        .filter_map(TestWrapping::from_name)
                        .collect(),
                )
            }
            "WithDumbMode" => config.dumb_mode = Some(first_symbol() != Some("SMART")),
            "WithExcludedPath" => {
                let path = args
                    .first()
                    .and_then(Arg::as_str)
                    .ok_or_else(|| Unsupported::new("`WithExcludedPath` without a path"))?;
                let only_methods = args.iter().any(|it| {
                    matches!(it, Arg::Named { name, value } if name == "onlyMethods" && value.as_bool() == Some(true))
                });
                let base = RsTestBase::new().with_excluded_path_only_methods(path, only_methods);
                config
                    .excluded_paths
                    .extend(base.config().excluded_paths.iter().cloned());
            }
            "ExpandMacros" => {
                let scope = match first_symbol() {
                    Some("ALL") => MacroExpansionScope::All,
                    Some("NONE") => MacroExpansionScope::None,
                    _ => MacroExpansionScope::Workspace,
                };
                let cache = args.iter().find_map(Arg::as_str).unwrap_or_default();
                config.expand_macros = Some((scope, cache.to_owned()));
            }
            "WithDisabledMacroExpansion" => config.disabled_macro_expansion = true,
            "CheckTestmarkHit" | "CheckTestmarkNotHit" => {
                for arg in args {
                    let symbol = match arg {
                        Arg::Symbol { name } => name.strip_suffix("::class").unwrap_or(name),
                        _ => return Err(Unsupported::new(format!("bad testmark {arg:?}"))),
                    };
                    let testmark = hooks.testmark(symbol).ok_or_else(|| {
                        Unsupported::new(format!("testmark `{symbol}` is not registered"))
                    })?;
                    config
                        .testmarks
                        .push((testmark, name == "CheckTestmarkHit"));
                }
            }
            "WithEnabledInspections" => config
                .enabled_inspections
                .extend(args.iter().filter_map(Arg::symbol_name).map(SmolStr::new)),
            "BatchMode" => config.batch_mode = true,
            "Test" => {
                if args
                    .iter()
                    .any(|it| matches!(it, Arg::Named { name, .. } if name == "expected"))
                {
                    expectation = Expectation::Failure;
                }
            }
            "Ignore" => return Err(Unsupported::new("ignored upstream")),
            _ => {}
        }
    }
    Ok((config, expectation))
}
