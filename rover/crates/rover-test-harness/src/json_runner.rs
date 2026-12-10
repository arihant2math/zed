//! The data-driven runner of the extracted intellij-rust test corpus in
//! `rover/testdata/intellij/`: literal test methods run directly from JSON through drivers keyed
//! by test base class and callee, with their annotations turned into a [`TestConfig`].

use std::collections::BTreeMap;
use std::fmt;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use rover_base::experiments::RsExperiments;
use rover_cargo::project::workspace::{Edition, FeatureState};
use rover_core::macros::decl::FragmentKind;
use rover_core::types::ty::{TyFloat, TyInteger, TyPrimitive};
use rover_ide::framework::InlayHintKind;
use rover_ide::refactoring::inline_value::InlineValueMode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::lexer::{ESCAPABLE_LITERALS_TOKEN_SET, RsEscapesLexer};
use rustc_hash::FxHashMap;
use serde::Deserialize;
use smol_str::SmolStr;

use crate::corpus::take_recorded_panic;
use crate::descriptors::ProjectDescriptor;
use crate::file_tree::file_tree_from_text;
use crate::fixture::{RsTestBase, TestConfig, parse_sem_ver};
use crate::golden::{GoldenDir, dirs};
use crate::harness::{
    AutoImportFixTestBase, CargoTomlLineMarkerProviderTestBase, CodeVisionTestCase,
    ExtractFunctionAnswers, HighlightFlags, ImplementMemberSelection, MirBuildTestBase,
    MirDataflowTestBase, ProcMacroAttributeTestBase, RsAddImportOnCopyPasteTestBase,
    RsAdjustmentTestBase, RsAnnotationTestBase, RsCodeFragmentCompletionTestBase,
    RsCompletionSortingTestBase, RsCompletionTestBase, RsConsoleCompletionTestBase,
    RsConsoleFoldingTestBase, RsControlFlowGraphTestBase, RsConvertJsonToStructCopyPasteTestBase,
    RsDocumentationTestBase, RsExtractFunctionTestBase, RsFoldingTestBase, RsFormatterTestBase,
    RsGenerateBaseTest, RsHighlightUsagesTestBase, RsImplementMembersTestBase,
    RsInlayHintsTestBase, RsInlayParameterHintsTestBase, RsInlineTestBase, RsInlineValueTestBase,
    RsIntentionTestBase, RsJoinLinesHandlerTestBase, RsLexerTestBase, RsLineMarkerProviderTestBase,
    RsLivenessTestBase, RsMacroExpansionTestBase, RsMacroGraphBuilderTestBase,
    RsMacroGraphWalkerTestBase, RsMemoryCategorizationTestBase, RsMoveTopLevelItemsTestBase,
    RsNeedsDropTestBase, RsParameterInfoHandlerTestBase, RsParsingTestBase,
    RsPostfixTemplateTestBase, RsQuickDefinitionTestBase, RsRenameTestBase, RsResolveLinkTestBase,
    RsResolveTestBase, RsShortTypeRenderingTestBase, RsSmartEnterProcessorTestBase,
    RsStatementUpDownMoverTestBase, RsStdlibResolveLinkTestBase, RsSurrounderTestBase,
    RsTyTraitObjectRegionTestBase, RsTypificationTestBase, RsTypingTestBase, StructMemberSelection,
    TestProcMacroAttribute, TodoItemsTestCase, check_by_text, check_by_text_with_live_template,
};
use crate::hooks::{
    DocLinkContext, HookError, MacroExpansionScope, MirDataflowAnalysis, ParameterInfoHandlerKind,
    TestEngineHooks, TypeRenderMode, engine_hooks,
};
use crate::rainbow::RsRainbowVisitorTestBase;
use crate::stdlib_cache::test_toolchain;
use crate::test_wrapping::TestWrapping;
use crate::toolchain::RsWithToolchainTestBase;
use crate::util::{intellij_testdata_dir, panic_message, prepend_indent, trim_indent};

/// An argument of a call or annotation, as extracted from Kotlin.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Arg {
    String { value: String },
    Literal { value: serde_json::Value },
    Char { value: String },
    Symbol { name: String },
    Call { callee: String, args: Vec<Arg> },
    Pair { first: Box<Arg>, second: Box<Arg> },
    Named { name: String, value: Box<Arg> },
    Code { text: String },
}

impl Arg {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Arg::String { value } | Arg::Char { value } => Some(value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Arg::Literal { value } => value.as_bool(),
            _ => None,
        }
    }

    /// The raw Kotlin of a `code` argument.
    pub fn as_code(&self) -> Option<&str> {
        match self {
            Arg::Code { text } => Some(text),
            _ => None,
        }
    }

    pub fn as_char(&self) -> Option<char> {
        match self {
            Arg::Char { value } => value.chars().next(),
            _ => None,
        }
    }

    /// The simple name of a symbol: `Foo` for `Foo::class`, `BAR` for `Enum.BAR`.
    pub fn symbol_name(&self) -> Option<&str> {
        match self {
            Arg::Symbol { name } => {
                let name = name.strip_suffix("::class").unwrap_or(name);
                Some(name.rsplit('.').next().unwrap_or(name))
            }
            _ => None,
        }
    }

    /// The strings of a string or a `listOf(...)`/`setOf(...)` of strings.
    pub fn as_strings(&self) -> Option<Vec<&str>> {
        match self {
            Arg::String { value } => Some(vec![value]),
            Arg::Call { callee, args } if callee.ends_with("Of") => {
                args.iter().map(Arg::as_str).collect()
            }
            _ => None,
        }
    }
}

/// An annotation of a test class or method.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Annotation {
    pub name: String,
    #[serde(default)]
    pub args: Vec<Arg>,
}

/// A call made directly by a test method.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Call {
    pub callee: String,
    pub args: Vec<Arg>,
    #[serde(default)]
    pub defined_in: Option<String>,
    #[serde(default)]
    pub type_args: Vec<String>,
}

impl Call {
    /// The positional (unnamed) arguments.
    pub fn positional(&self) -> Vec<&Arg> {
        self.args
            .iter()
            .filter(|it| !matches!(it, Arg::Named { .. }))
            .collect()
    }

    pub fn named(&self, name: &str) -> Option<&Arg> {
        self.args.iter().find_map(|it| match it {
            Arg::Named {
                name: arg_name,
                value,
            } if arg_name == name => Some(&**value),
            _ => None,
        })
    }

    pub fn named_bool(&self, name: &str) -> Option<bool> {
        self.named(name).and_then(Arg::as_bool)
    }

    /// The `index`-th positional string argument.
    pub fn string(&self, index: usize) -> Result<&str, Unsupported> {
        self.positional()
            .get(index)
            .and_then(|it| it.as_str())
            .ok_or_else(|| {
                Unsupported::new(format!(
                    "`{}` needs a string argument #{index}",
                    self.callee
                ))
            })
    }

    /// The `index`-th positional `code` argument.
    pub fn code(&self, index: usize) -> Result<&str, Unsupported> {
        self.positional()
            .get(index)
            .and_then(|it| it.as_code())
            .ok_or_else(|| {
                Unsupported::new(format!("`{}` needs a code argument #{index}", self.callee))
            })
    }

    pub fn optional_string(&self, index: usize) -> Option<&str> {
        self.positional().get(index).and_then(|it| it.as_str())
    }
}

/// A test method.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TestMethod {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<Annotation>,
    pub calls: Vec<Call>,
    pub fully_literal: bool,
    #[serde(default)]
    pub body: Option<String>,
}

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// One Kotlin test file of the corpus.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CorpusFile {
    pub file: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub package: String,
    /// Empty for files without a test class.
    #[serde(default, deserialize_with = "null_as_default")]
    pub class: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub base_classes: Vec<String>,
    #[serde(default)]
    pub base_class_args: Vec<Arg>,
    #[serde(default)]
    pub class_annotations: Vec<Annotation>,
    pub methods: Vec<TestMethod>,
    #[serde(default)]
    pub helpers: Vec<String>,
    /// The source of the properties the class declares, e.g.
    /// `override val followMacroExpansions: Boolean get() = true`.
    #[serde(default)]
    pub properties: Vec<String>,
}

impl CorpusFile {
    #[track_caller]
    pub fn load(path: &Path) -> CorpusFile {
        let text = std::fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()))
    }

    /// The corpus file of the Kotlin file `kotlin_path` (relative to intellij-rust), e.g.
    /// `src/test/kotlin/org/rust/lang/core/resolve/RsResolveTest.kt`.
    #[track_caller]
    pub fn load_kotlin(kotlin_path: &str) -> CorpusFile {
        let relative = kotlin_path.strip_suffix(".kt").unwrap_or(kotlin_path);
        CorpusFile::load(&intellij_testdata_dir().join(format!("{relative}.json")))
    }

    /// The class and its base classes, nearest first.
    pub fn class_chain(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.class.as_str()).chain(self.base_classes.iter().map(String::as_str))
    }

    /// The simple names of the class symbols passed to the base class constructor, e.g. the
    /// inspection of an `RsInspectionsTestBase(RsFooInspection::class)` subclass.
    pub fn base_class_symbols(&self) -> Vec<&str> {
        self.base_class_args
            .iter()
            .filter_map(Arg::symbol_name)
            .collect()
    }

    /// The value of the boolean property `name` the class overrides with a constant, e.g.
    /// `Some(true)` for `override val name: Boolean get() = true`.
    pub fn overridden_boolean_property(&self, name: &str) -> Option<bool> {
        match self.overridden_property_value(name)?.as_str() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }
    }

    /// The value of the string property `name` the class overrides with a plain literal, e.g.
    /// `Some("Rust.GenerateGetter")` for `override val name: String = "Rust.GenerateGetter"`.
    pub fn overridden_string_property(&self, name: &str) -> Option<String> {
        let value = self.overridden_property_value(name)?;
        let literal = value.strip_prefix('"')?.strip_suffix('"')?;
        if literal.contains(['"', '\\', '$']) {
            return None;
        }
        Some(literal.to_owned())
    }

    /// The source of the constant the class overrides the property `name` with, after the
    /// last `=` of `override val name: T = value` or `override val name: T get() = value`.
    pub fn overridden_property_value(&self, name: &str) -> Option<String> {
        self.properties.iter().find_map(|property| {
            let property = property.split_whitespace().collect::<Vec<_>>().join(" ");
            let rest = property.strip_prefix("override val ")?.strip_prefix(name)?;
            if !rest.starts_with([':', ' ', '=']) {
                return None;
            }
            Some(rest.rsplit_once('=')?.1.trim().to_owned())
        })
    }

    /// The plain string literal the class overrides the function `name` with, e.g.
    /// `override fun getBasePath() = "org/rust/fixtures"`.
    pub fn overridden_string_function(&self, name: &str) -> Option<&str> {
        self.helpers.iter().find_map(|helper| {
            let rest = helper
                .trim()
                .strip_prefix("override fun ")?
                .strip_prefix(name)?;
            let rest = rest.trim_start().strip_prefix("()")?.trim_start();
            let literal = rest.strip_prefix('=')?.trim();
            let literal = literal.strip_prefix('"')?.strip_suffix('"')?;
            (!literal.contains(['"', '\\', '$'])).then_some(literal)
        })
    }

    pub fn base_class_strings(&self) -> Vec<&str> {
        self.base_class_args
            .iter()
            .filter_map(Arg::as_str)
            .collect()
    }
}

/// All corpus files below `rover/testdata/intellij`, sorted.
pub fn corpus_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = walkdir::WalkDir::new(intellij_testdata_dir())
        .into_iter()
        .filter_map(Result::ok)
        .map(walkdir::DirEntry::into_path)
        .filter(|it| it.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    files
}

/// The test classes of the corpus that JUnit runs and that extend `class`, directly or not:
/// the classes that run the test methods `class` declares.
pub fn corpus_subclasses(class: &str) -> Vec<CorpusFile> {
    corpus_files()
        .iter()
        .map(|path| CorpusFile::load(path))
        .filter(|file| {
            file.kind.as_deref() == Some("class") && file.base_classes.iter().any(|it| it == class)
        })
        .collect()
}

/// The header of a class declared in a corpus file, the test class of the file or another one.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CorpusClass {
    pub class: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub base_classes: Vec<String>,
    #[serde(default)]
    pub base_class_args: Vec<Arg>,
}

/// The headers of all classes declared in a corpus file.
#[derive(Deserialize)]
struct CorpusFileClasses {
    #[serde(default, deserialize_with = "null_as_default")]
    class: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    base_classes: Vec<String>,
    #[serde(default)]
    base_class_args: Vec<Arg>,
    #[serde(default)]
    other_classes: Vec<CorpusClass>,
}

impl CorpusFileClasses {
    #[track_caller]
    fn load(path: &Path) -> CorpusFileClasses {
        let text = std::fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()))
    }

    fn into_classes(self) -> impl Iterator<Item = CorpusClass> {
        let main = CorpusClass {
            class: self.class,
            kind: self.kind,
            base_classes: self.base_classes,
            base_class_args: self.base_class_args,
        };
        std::iter::once(main)
            .filter(|it| !it.class.is_empty())
            .chain(self.other_classes)
    }
}

/// The classes of the corpus that JUnit runs and that extend `base`, directly or not, declared
/// as the test class of their file or besides it, each with the arguments passed to the
/// constructor of `base`, through the abstract classes between them, e.g. `IterPostfixTemplate::class`
/// for `ForPostFixTemplateTest : IterPostFixTemplateTestBase("for")` and
/// `IterPostFixTemplateTestBase(key) : RsPostfixTemplateTest(IterPostfixTemplate::class, key)`.
pub fn corpus_subclasses_with_base_args(base: &str) -> Vec<(CorpusClass, Vec<Arg>)> {
    let classes: Vec<CorpusClass> = corpus_files()
        .iter()
        .flat_map(|path| CorpusFileClasses::load(path).into_classes())
        .collect();
    let by_name: FxHashMap<&str, &CorpusClass> =
        classes.iter().map(|it| (it.class.as_str(), it)).collect();
    let base_args = |class: &CorpusClass| -> Option<Vec<Arg>> {
        let index = class.base_classes.iter().position(|it| it == base)?;
        let declaring = match index.checked_sub(1) {
            Some(subclass) => by_name.get(class.base_classes[subclass].as_str())?,
            None => class,
        };
        Some(declaring.base_class_args.clone())
    };
    classes
        .iter()
        .filter(|it| it.kind.as_deref() == Some("class"))
        .filter_map(|it| Some((it.clone(), base_args(it)?)))
        .collect()
}

/// Why a test method cannot run from the corpus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported(pub String);

impl Unsupported {
    pub fn new(reason: impl Into<String>) -> Unsupported {
        Unsupported(reason.into())
    }
}

impl fmt::Display for Unsupported {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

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

/// What a driver gets to run one call.
pub struct DriverContext<'a> {
    pub runner: &'a CorpusRunner,
    pub file: &'a CorpusFile,
    pub method: &'a TestMethod,
    pub call: &'a Call,
    pub config: TestConfig,
}

impl DriverContext<'_> {
    pub fn base(&self) -> RsTestBase {
        RsTestBase::new()
            .named(&self.method.name)
            .with_config(self.config.clone())
    }
}

/// Runs one call of a test method; fails by panicking.
pub type Driver = fn(&DriverContext<'_>) -> Result<(), Unsupported>;

/// What a hand-ported test method gets to run.
pub struct MethodContext<'a> {
    pub runner: &'a CorpusRunner,
    pub file: &'a CorpusFile,
    pub method: &'a TestMethod,
    pub config: TestConfig,
}

impl MethodContext<'_> {
    pub fn base(&self) -> RsTestBase {
        RsTestBase::new()
            .named(&self.method.name)
            .with_config(self.config.clone())
    }

    /// Runs `body` on a fixture of this test, like `runTestRunnable`.
    #[track_caller]
    pub fn run(&self, body: impl Fn(&mut crate::fixture::TestFixture)) {
        self.base().run(body);
    }

    /// Calls the helper `callee` of the test class with `args` through the driver of literal
    /// calls, for test methods computing the arguments of their helper calls.
    #[track_caller]
    pub fn call(&self, callee: &str, args: Vec<Arg>) {
        let call = Call {
            callee: callee.to_owned(),
            args,
            defined_in: None,
            type_args: Vec::new(),
        };
        let Some(driver) = self.runner.find_driver(self.file, &call, true) else {
            panic::panic_any(HookError::Unsupported(format!(
                "no driver for `{}.{callee}`",
                self.file.class
            )));
        };
        let result = driver(&DriverContext {
            runner: self.runner,
            file: self.file,
            method: self.method,
            call: &call,
            config: self.config.clone(),
        });
        if let Err(reason) = result {
            panic::panic_any(HookError::Unsupported(reason.0));
        }
    }
}

impl<'a> MethodContext<'a> {
    /// This context with `set_up` run when fixtures are set up, like a `with...` helper
    /// wrapping the test body.
    pub fn with_set_up(
        &self,
        set_up: impl Fn(&mut crate::fixture::TestFixture) + Send + Sync + 'static,
    ) -> MethodContext<'a> {
        let mut config = self.config.clone();
        config.set_up.push(Arc::new(set_up));
        MethodContext {
            runner: self.runner,
            file: self.file,
            method: self.method,
            config,
        }
    }

    /// [`MethodContext::call`] with string arguments.
    #[track_caller]
    pub fn call_str(&self, callee: &str, args: &[&str]) {
        self.call(callee, args.iter().map(|it| Arg::string(*it)).collect());
    }
}

impl Arg {
    /// A string argument.
    pub fn string(value: impl Into<String>) -> Arg {
        Arg::String {
            value: value.into(),
        }
    }

    /// A `listOf(...)` of strings.
    pub fn strings<S: Into<String>>(values: impl IntoIterator<Item = S>) -> Arg {
        Arg::Call {
            callee: "listOf".to_owned(),
            args: values.into_iter().map(Arg::string).collect(),
        }
    }

    /// A named argument.
    pub fn named(name: &str, value: Arg) -> Arg {
        Arg::Named {
            name: name.to_owned(),
            value: Box::new(value),
        }
    }

    /// A literal like `true` or `5`.
    pub fn literal(value: impl Into<serde_json::Value>) -> Arg {
        Arg::Literal {
            value: value.into(),
        }
    }

    /// A symbol like `Foo::class` or `Enum.VARIANT`.
    pub fn symbol(name: &str) -> Arg {
        Arg::Symbol {
            name: name.to_owned(),
        }
    }
}

/// The hand port of a test method as a plain function; fails by panicking.
pub type PortedTest = fn(&MethodContext<'_>);

/// The name under which a Kotlin test method is ported: `test foo::Bar()` becomes
/// `test_foo_bar`, the name of the Rust function porting it.
pub fn ported_name(kotlin_method: &str) -> String {
    let mut name = String::with_capacity(kotlin_method.len());
    for c in kotlin_method.chars() {
        if c.is_ascii_alphanumeric() {
            name.push(c.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('_') {
            name.push('_');
        }
    }
    while name.ends_with('_') {
        name.pop();
    }
    name
}

/// Registers hand-ported test methods of a Kotlin test class, each a [`PortedTest`] named
/// after the [`ported_name`] of its method:
/// `register_ported!(runner, "RsDbgFilterTest", [test_dbg_with_argument, ...])`.
#[macro_export]
macro_rules! register_ported {
    ($runner:expr, $class:literal, [$($test:path),* $(,)?]) => {
        $(
            $runner.register_ported(
                $class,
                ::std::stringify!($test).rsplit("::").next().unwrap_or_default().trim(),
                $test,
            );
        )*
    };
}

/// Why a test cannot run here, given its configuration.
pub type SkipTestReason = fn(&RsTestBase) -> Option<String>;

/// A hand-ported test method, for methods that are not fully literal; fails by panicking.
pub type MethodDriver = Box<dyn Fn(&MethodContext<'_>) -> Result<(), Unsupported> + Send + Sync>;

fn highlight_flags(call: &Call, defaults: HighlightFlags) -> HighlightFlags {
    HighlightFlags {
        check_warn: call.named_bool("checkWarn").unwrap_or(defaults.check_warn),
        check_info: call.named_bool("checkInfo").unwrap_or(defaults.check_info),
        check_weak_warn: call
            .named_bool("checkWeakWarn")
            .unwrap_or(defaults.check_weak_warn),
        ignore_extra_highlighting: call
            .named_bool("ignoreExtraHighlighting")
            .unwrap_or(defaults.ignore_extra_highlighting),
    }
}

/// The inspection of intermediate test bases that pass it to `RsInspectionsTestBase` themselves.
const INSPECTIONS_OF_BASES: &[(&str, &str)] = &[
    ("AutoImportFixTestBase", "RsUnresolvedReferenceInspection"),
    (
        "ConvertToTyUsingTraitMethodFixTestBase",
        "RsTypeCheckInspection",
    ),
    ("RsSSRTestBase", "SSBasedInspection"),
];

/// The annotator and inspection classes of an overridden `createAnnotationFixture`, e.g.
/// `RsAnnotationTestFixture(this, myFixture, annotatorClasses = listOf(A::class, B::class))`.
fn custom_annotation_fixture_classes(file: &CorpusFile) -> Option<Vec<String>> {
    let helper = file
        .helpers
        .iter()
        .find(|it| it.contains("fun createAnnotationFixture"))?;
    let class = regex::Regex::new(r"(\w+)::class").expect("invariant: a valid regex");
    Some(
        class
            .captures_iter(helper)
            .map(|it| it[1].to_owned())
            .collect(),
    )
}

/// The annotation test base of the class: its annotators or its inspection.
pub fn annotation_base(ctx: &DriverContext<'_>) -> RsAnnotationTestBase {
    let mut symbols: Vec<String> = ctx
        .file
        .base_class_symbols()
        .into_iter()
        .map(str::to_owned)
        .collect();
    if symbols.is_empty() {
        if let Some(classes) = custom_annotation_fixture_classes(ctx.file) {
            symbols = classes;
        } else if let Some((_, inspection)) = INSPECTIONS_OF_BASES
            .iter()
            .find(|(base, _)| ctx.file.class_chain().any(|it| it == *base))
        {
            symbols.push((*inspection).to_owned());
        }
    }
    let symbols: Vec<&str> = symbols.iter().map(String::as_str).collect();
    let is_inspection = ctx
        .file
        .base_classes
        .iter()
        .any(|it| it == "RsInspectionsTestBase");
    let mut base = if is_inspection {
        RsAnnotationTestBase::with_inspection(symbols.first().copied().unwrap_or_default())
    } else {
        RsAnnotationTestBase::with_annotators(&symbols)
    };
    if ctx
        .file
        .helpers
        .iter()
        .any(|it| it.contains("registerSeverities"))
    {
        base = base.register_color_severities();
    }
    base.with_config(ctx.config.clone()).named(&ctx.method.name)
}

fn annotation_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = annotation_base(ctx);
    match call.callee.as_str() {
        "checkByText" => base.check_by_text_with(
            call.string(0)?,
            highlight_flags(call, HighlightFlags::default()),
        ),
        "checkByCodeFragment" => {
            let constructor = call
                .code(2)?
                .strip_prefix("::")
                .ok_or_else(|| Unsupported::new("the fragment constructor is not a reference"))?;
            base.check_by_code_fragment(
                call.string(0)?,
                call.string(1)?,
                constructor,
                highlight_flags(call, HighlightFlags::default()),
            )
        }
        "checkErrors" => base.check_errors(call.string(0)?),
        "checkWarnings" => base.check_warnings(call.string(0)?),
        "checkInfo" => base.check_info(call.string(0)?),
        "checkHighlighting" => base.check_by_text_with(
            call.string(0)?,
            HighlightFlags {
                ignore_extra_highlighting: call
                    .positional()
                    .get(1)
                    .and_then(|it| it.as_bool())
                    .or_else(|| call.named_bool("ignoreExtraHighlighting"))
                    .unwrap_or(true),
                ..HighlightFlags::ERRORS
            },
        ),
        "checkByFileTree" => base.check_by_file_tree(
            call.string(0)?,
            highlight_flags(call, HighlightFlags::default()),
            call.named_bool("stubOnly").unwrap_or(true),
        ),
        "checkFixByText" => base.check_fix_by_text_with(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
            highlight_flags(call, HighlightFlags::default()),
        ),
        "checkFixByTextWithLiveTemplate" => {
            let file_name = call
                .named("fileName")
                .or_else(|| call.positional().get(4).copied());
            if file_name.is_some_and(|it| it.as_str() != Some("main.rs"))
                || call.positional().len() > 5
            {
                return Err(Unsupported::new(
                    "`checkFixByTextWithLiveTemplate` with a file name or positional flags",
                ));
            }
            base.check_fix_by_text_with_live_template(
                call.string(0)?,
                call.string(1)?,
                call.string(2)?,
                call.string(3)?,
                highlight_flags(call, HighlightFlags::default()),
            )
        }
        "checkFixByTextWithoutHighlighting" => base.check_fix_by_text_without_highlighting(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
        ),
        "checkFixByFileTree" => {
            let flag = |index: usize, name: &str, default: bool| match call
                .named(name)
                .or_else(|| call.positional().get(index).copied())
            {
                Some(arg) => arg.as_bool().ok_or_else(|| {
                    Unsupported::new(format!("`checkFixByFileTree` has a non-literal `{name}`"))
                }),
                None => Ok(default),
            };
            let flags = HighlightFlags {
                check_warn: flag(3, "checkWarn", true)?,
                check_info: flag(4, "checkInfo", false)?,
                check_weak_warn: flag(5, "checkWeakWarn", false)?,
                ..HighlightFlags::default()
            };
            base.check_fix_by_file_tree(
                call.string(0)?,
                call.string(1)?,
                call.string(2)?,
                flags,
                flag(6, "stubOnly", true)?,
            )
        }
        "checkFixByFileTreeWithoutHighlighting" => base
            .check_fix_by_file_tree_without_highlighting(
                call.string(0)?,
                call.string(1)?,
                call.string(2)?,
            ),
        "checkFixIsUnavailable" => base.check_fix_is_unavailable_with(
            call.string(0)?,
            call.string(1)?,
            highlight_flags(call, HighlightFlags::default()),
        ),
        "checkFixIsUnavailableByFileTree" => base.check_fix_is_unavailable_by_file_tree(
            call.string(0)?,
            call.string(1)?,
            highlight_flags(call, HighlightFlags::default()),
            call.named_bool("stubOnly").unwrap_or(true),
        ),
        "checkFixAvailableInSelectionOnly" => base.check_fix_available_in_selection_only(
            call.string(0)?,
            call.string(1)?,
            highlight_flags(call, HighlightFlags::default()),
        ),
        "checkDontTouchAstInOtherFiles" => {
            let arg = |name: &str, index: usize| {
                call.named(name)
                    .or_else(|| call.positional().get(index).copied())
            };
            let non_literal =
                |name: &str, arg: &Arg| Unsupported::new(format!("non-literal `{name}`: {arg:?}"));
            let check_info = arg("checkInfo", 1)
                .map(|it| it.as_bool().ok_or_else(|| non_literal("checkInfo", it)))
                .transpose()?
                .unwrap_or(false);
            let file_path = arg("filePath", 2)
                .map(|it| it.as_str().ok_or_else(|| non_literal("filePath", it)))
                .transpose()?;
            base.check_dont_touch_ast_in_other_files(call.string(0)?, check_info, file_path)
        }
        other => {
            return Err(Unsupported::new(format!(
                "no annotation driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `RemoveDbgFixesTest`: `checkFixByText(before, after)` checks the "Remove dbg!" fix by file
/// tree without highlighting, `checkFixIsUnavailable(text)` checks that the fix is unavailable.
fn remove_dbg_fixes_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    const FIX_NAME: &str = "Remove dbg!";
    let call = ctx.call;
    let base = annotation_base(ctx);
    match call.callee.as_str() {
        "checkFixByText" => base.check_fix_by_file_tree_without_highlighting(
            FIX_NAME,
            call.string(0)?,
            call.string(1)?,
        ),
        "checkFixIsUnavailable" => {
            base.check_fix_is_unavailable_with(FIX_NAME, call.string(0)?, HighlightFlags::default())
        }
        other => {
            return Err(Unsupported::new(format!(
                "no `RemoveDbgFixesTest` driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `RsUnresolvedReferenceInspectionTest.checkByText(text, ignoreWithoutQuickFix)` and
/// `checkByFileTree(text, ignoreWithoutQuickFix)`, which set the inspection option around the
/// checks of the base class.
fn unresolved_reference_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let Some(ignore_without_quick_fix) = call.positional().get(1).copied() else {
        return annotation_driver(ctx);
    };
    let ignore_without_quick_fix = ignore_without_quick_fix.as_bool().ok_or_else(|| {
        Unsupported::new(format!(
            "non-literal `ignoreWithoutQuickFix`: {ignore_without_quick_fix:?}"
        ))
    })?;
    let base = annotation_base(ctx).inspection_option(
        "RsUnresolvedReferenceInspection",
        "ignoreWithoutQuickFix",
        ignore_without_quick_fix.into(),
    );
    match call.callee.as_str() {
        "checkByText" => base.check_by_text(call.string(0)?),
        "checkByFileTree" => {
            base.check_by_file_tree(call.string(0)?, HighlightFlags::default(), true)
        }
        other => {
            return Err(Unsupported::new(format!(
                "no unresolved reference driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `RsReferenceImporterTest.doTest(before, after, enabled)` and `doTestNotChanged(code,
/// enabled)`, which is `doTest(code, code, enabled)`.
fn reference_importer_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let (before, after, enabled_index) = match call.callee.as_str() {
        "doTest" => (call.string(0)?, call.string(1)?, 2),
        "doTestNotChanged" => (call.string(0)?, call.string(0)?, 1),
        other => {
            return Err(Unsupported::new(format!(
                "no `RsReferenceImporterTest` driver for `{other}`"
            )));
        }
    };
    let enabled = match call
        .named("enabled")
        .or_else(|| call.positional().get(enabled_index).copied())
    {
        Some(arg) => arg
            .as_bool()
            .ok_or_else(|| Unsupported::new(format!("non-literal `enabled`: {arg:?}")))?,
        None => true,
    };
    annotation_base(ctx).check_unambiguous_imports_on_the_fly(before, after, enabled);
    Ok(())
}

/// `RsDocHighlightingAnnotatorTest.checkHighlightingStrict`:
/// `annotationFixture.checkHighlighting(text, ignoreExtraHighlighting = false)`.
fn highlighting_strict_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    annotation_base(ctx).check_by_text_with(ctx.call.string(0)?, HighlightFlags::ERRORS);
    Ok(())
}

/// `RsSSRTestBase.doTest`: with the `SSR` experiment enabled, registers a structural search
/// inspection for the Rust pattern (`StructuralSearchProfileActionProvider.createNewInspection`)
/// as a configuration of `SSBasedInspection`, then `checkWarnings`.
fn ssr_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let configuration = serde_json::json!({
        "fileType": "Rust",
        "searchPattern": crate::util::trim_indent(call.string(1)?),
    });
    annotation_base(ctx)
        .experimental_feature(RsExperiments::SSR, true)
        .inspection_option(
            "SSBasedInspection",
            "configurations",
            serde_json::Value::Array(vec![configuration]),
        )
        .check_warnings(call.string(0)?);
    Ok(())
}

/// `RsNeedlessLifetimesInspectionTest.doTest`: `checkFixIsUnavailable` with only the text,
/// `checkFixByText` with before and after, both of the "Elide lifetimes" fix with weak warnings.
fn needless_lifetimes_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    const FIX_NAME: &str = "Elide lifetimes";
    let call = ctx.call;
    let base = annotation_base(ctx);
    let flags = HighlightFlags {
        check_weak_warn: true,
        ..HighlightFlags::default()
    };
    match call.positional().len() {
        1 => base.check_fix_is_unavailable_with(FIX_NAME, call.string(0)?, flags),
        2 => base.check_fix_by_text_with(FIX_NAME, call.string(0)?, call.string(1)?, flags),
        n => {
            return Err(Unsupported::new(format!(
                "no `doTest` overload with {n} arguments"
            )));
        }
    }
    Ok(())
}

/// `RsWhileTrueLoopInspectionTest.checkFix(before, after)`: `checkFixByText` of the "Use `loop`"
/// fix with weak warnings.
fn while_true_loop_fix_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    annotation_base(ctx).check_fix_by_text_with(
        "Use `loop`",
        call.string(0)?,
        call.string(1)?,
        HighlightFlags {
            check_weak_warn: true,
            ..HighlightFlags::default()
        },
    );
    Ok(())
}

/// `RsDuplicatedTraitMethodBindingInspectionTest.doTest`: `checkByText(code, checkWeakWarn = true)`.
fn weak_warnings_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    annotation_base(ctx).check_by_text_with(
        ctx.call.string(0)?,
        HighlightFlags {
            check_weak_warn: true,
            ..HighlightFlags::default()
        },
    );
    Ok(())
}

/// `DoctestFixTest.doTest(fixName, before, after)`: the fix applies to code in a doctest of
/// `lib.rs`.
fn doctest_fix_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    const TEMPLATE: &str = "\
//- lib.rs
/// Lorem ipsum documentali Rust epmaxle tragi. Funebar
/// illi _qutiden_ nekto __ulimami_.
///
/// ```
%s
/// ```
///
/// Nor amibal queto [tidi] oureteba.
///
/// [tidi]: https://www.example.com
struct Foo;";
    let call = ctx.call;
    let template = |text: &str| TEMPLATE.replace("%s", &prepend_indent(&trim_indent(text), "/// "));
    annotation_base(ctx).check_fix_by_file_tree(
        call.string(0)?,
        &template(call.string(1)?),
        &template(call.string(2)?),
        HighlightFlags {
            check_warn: false,
            check_info: false,
            check_weak_warn: false,
            ..HighlightFlags::default()
        },
        true,
    );
    Ok(())
}

/// `RsConvertJsonToStructCopyPasteTest.doCopyPasteTest(before, after, toPaste, hasSerde)` and
/// `doCopyPasteTestWithLiveTemplate(before, after, toPaste, toType, hasSerde)`.
fn copy_paste_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = RsConvertJsonToStructCopyPasteTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    let with_live_template = call.callee == "doCopyPasteTestWithLiveTemplate";
    let positional = call.positional();
    let has_serde_index = if with_live_template { 4 } else { 3 };
    let has_serde = match call
        .named("hasSerde")
        .or_else(|| positional.get(has_serde_index).copied())
    {
        Some(arg) => arg.as_bool().ok_or_else(|| {
            Unsupported::new(format!("`{}` has a non-literal `hasSerde`", call.callee))
        })?,
        None => false,
    };
    let (before, after, to_paste) = (call.string(0)?, call.string(1)?, call.string(2)?);
    if with_live_template {
        let to_type = call.named("toType").and_then(Arg::as_str);
        let to_type = match to_type {
            Some(to_type) => to_type,
            None => call.string(3)?,
        };
        base.do_copy_paste_test_with_live_template(before, after, to_paste, to_type, has_serde);
    } else {
        base.do_copy_paste_test(before, after, to_paste, has_serde);
    }
    Ok(())
}

/// `RsAddImportOnCopyPasteTest.doCopyPasteTest(before, after)`.
fn add_import_on_copy_paste_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    RsAddImportOnCopyPasteTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_copy_paste_test(call.string(0)?, call.string(1)?);
    Ok(())
}

/// The checks of `AutoImportFixTestBase`.
fn auto_import_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = AutoImportFixTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    let check_optimize_imports = || match call
        .named("checkOptimizeImports")
        .or_else(|| call.positional().get(2).copied())
    {
        Some(arg) => arg.as_bool().ok_or_else(|| {
            Unsupported::new(format!("non-literal `checkOptimizeImports`: {arg:?}"))
        }),
        None => Ok(true),
    };
    let strings = |index: usize| -> Result<Vec<&str>, Unsupported> {
        call.positional()
            .get(index)
            .and_then(|it| it.as_strings())
            .ok_or_else(|| Unsupported::new("the expected elements are not literal"))
    };
    match call.callee.as_str() {
        "checkAutoImportFixByText" => base.check_auto_import_fix_by_text(
            call.string(0)?,
            call.string(1)?,
            check_optimize_imports()?,
        ),
        "checkAutoImportFixIsUnavailable" => {
            base.check_auto_import_fix_is_unavailable(call.string(0)?)
        }
        "checkAutoImportFixIsUnavailableByFileTree" => {
            base.check_auto_import_fix_is_unavailable_by_file_tree(call.string(0)?)
        }
        "checkAutoImportFixByTextWithoutHighlighting" => base
            .check_auto_import_fix_by_text_without_highlighting(call.string(0)?, call.string(1)?),
        "checkAutoImportFixByFileTree" => base.check_auto_import_fix_by_file_tree(
            call.string(0)?,
            call.string(1)?,
            check_optimize_imports()?,
        ),
        "checkAutoImportFixByFileTreeWithoutHighlighting" => base
            .check_auto_import_fix_by_file_tree_without_highlighting(
                call.string(0)?,
                call.string(1)?,
            ),
        "checkAutoImportFixByTextWithMultipleChoice" => base
            .check_auto_import_fix_by_text_with_multiple_choice(
                call.string(0)?,
                &strings(1)?,
                call.string(2)?,
                call.string(3)?,
            ),
        "checkAutoImportFixByFileTreeWithMultipleChoice" => base
            .check_auto_import_fix_by_file_tree_with_multiple_choice(
                call.string(0)?,
                &strings(1)?,
                call.string(2)?,
                call.string(3)?,
            ),
        "checkAutoImportVariantsByText" => {
            base.check_auto_import_variants_by_text(call.string(0)?, &strings(1)?)
        }
        other => {
            return Err(Unsupported::new(format!(
                "no auto-import driver for `{other}`"
            )));
        }
    }
    Ok(())
}

fn resolve_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = RsResolveTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    match call.callee.as_str() {
        "checkByCode" => match call.optional_string(1) {
            Some(file_name) => base.check_by_code_in(call.string(0)?, file_name),
            None => base.check_by_code(call.string(0)?),
        },
        "checkByCodeGeneric" => {
            let [target_class] = call.type_args.as_slice() else {
                return Err(Unsupported::new(
                    "`checkByCodeGeneric` without a single type argument",
                ));
            };
            let target_class = target_class.rsplit('.').next().unwrap_or(target_class);
            let file_name = call
                .optional_string(1)
                .or_else(|| call.named("fileName").and_then(Arg::as_str))
                .unwrap_or("main.rs");
            base.check_by_code_generic(call.string(0)?, target_class, file_name);
        }
        "stubOnlyResolve" => base.stub_only_resolve(call.string(0)?),
        "checkResolve" => base.stub_only_resolve_to_containing_file(call.string(0)?),
        other => return Err(Unsupported::new(format!("no resolve driver for `{other}`"))),
    }
    Ok(())
}

/// `RsFilePathResolveTest.checkResolve`: `stubOnlyResolve<RsLitExpr>` resolving to the file
/// or directory named by the literal.
fn file_path_resolve_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsResolveTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .stub_only_resolve(ctx.call.string(0)?);
    Ok(())
}

/// `RsStdlibResolveTest.resolveDeriveTraits`: each derivable std trait, by name and by full
/// path, resolves into its source file in `core`.
fn resolve_derive_traits_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    const TRAIT_TO_PATH: [(&str, &str); 9] = [
        ("std::marker::Clone", "clone.rs"),
        ("std::marker::Copy", "marker.rs"),
        ("std::fmt::Debug", "fmt/mod.rs"),
        ("std::default::Default", "default.rs"),
        ("std::cmp::Eq", "cmp.rs"),
        ("std::hash::Hash", "hash/mod.rs"),
        ("std::cmp::Ord", "cmp.rs"),
        ("std::cmp::PartialEq", "cmp.rs"),
        ("std::cmp::PartialOrd", "cmp.rs"),
    ];
    let base = RsResolveTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    for (trait_path, path) in TRAIT_TO_PATH {
        let check = |name: &str| {
            let padding = " ".repeat(name.len() - 1);
            base.stub_only_resolve(&format!(
                "\
//- main.rs
    #[derive({name})]
           {padding}//^ ...core/src/{path}
    struct Foo;
"
            ));
        };
        check(trait_path.rsplit("::").next().unwrap_or(trait_path));
        check(trait_path);
    }
    Ok(())
}

fn multi_resolve_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsResolveTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check_multi_resolve(ctx.call.string(0)?);
    Ok(())
}

fn typification_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = RsTypificationTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    let description = call
        .optional_string(1)
        .or_else(|| call.named("description").and_then(Arg::as_str))
        .unwrap_or_default();
    let allow_errors = call.named_bool("allowErrors").unwrap_or(false);
    match call.callee.as_str() {
        "testExpr" => base.test_expr_with(call.string(0)?, description, allow_errors),
        "stubOnlyTypeInfer" => {
            base.stub_only_type_infer_with(call.string(0)?, description, allow_errors)
        }
        other => {
            return Err(Unsupported::new(format!(
                "no typification driver for `{other}`"
            )));
        }
    }
    Ok(())
}

fn index_type_inference_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    const INDEX_LANG_ITEM: &str = r#"
            #[lang = "index"]
            pub trait Index<Idx: ?Sized> {
                type Output: ?Sized;
                fn index(&self, index: Idx) -> &Self::Output;
            }
        "#;
    let code = format!("{INDEX_LANG_ITEM}\n\n{}", ctx.call.string(0)?);
    RsTypificationTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .test_expr(&code);
    Ok(())
}

fn type_resolving_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let positional = call.positional();
    let mode = call.named("renderMode").or(positional.get(1).copied());
    let mode = match mode.map(|it| it.symbol_name().ok_or(it)) {
        None | Some(Ok("DEFAULT")) => TypeRenderMode::Default,
        Some(Ok("WITH_LIFETIMES")) => TypeRenderMode::WithLifetimes,
        Some(Ok("WITH_ALIAS_NAMES")) => TypeRenderMode::WithAliasNames,
        Some(Ok(other)) => return Err(Unsupported::new(format!("unknown render mode `{other}`"))),
        Some(Err(arg)) => return Err(Unsupported::new(format!("non-literal render mode {arg:?}"))),
    };
    let normalize = match call.named("normalize").or(positional.get(2).copied()) {
        Some(arg) => arg
            .as_bool()
            .ok_or_else(|| Unsupported::new(format!("non-literal `normalize`: {arg:?}")))?,
        None => false,
    };
    RsTypificationTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .test_type(call.string(0)?, mode, normalize);
    Ok(())
}

fn short_type_rendering_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsShortTypeRenderingTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .test_short_type_expr(ctx.call.string(0)?);
    Ok(())
}

fn adjustment_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = RsAdjustmentTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    match call.callee.as_str() {
        "testExpr" => base.test_expr(call.string(0)?),
        "testFieldShorthand" => base.test_field_shorthand(call.string(0)?),
        other => {
            return Err(Unsupported::new(format!(
                "no adjustment driver for `{other}`"
            )));
        }
    }
    Ok(())
}

fn memory_categorization_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let description = call
        .optional_string(1)
        .or_else(|| call.named("description").and_then(Arg::as_str))
        .unwrap_or_default();
    RsMemoryCategorizationTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .test_expr(call.string(0)?, description);
    Ok(())
}

fn liveness_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsLivenessTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check(ctx.call.string(0)?);
    Ok(())
}

fn needs_drop_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let before_code = match call
        .named("beforeCode")
        .or(call.positional().get(1).copied())
    {
        Some(arg) => arg
            .as_str()
            .ok_or_else(|| Unsupported::new(format!("non-literal `beforeCode`: {arg:?}")))?,
        None => "",
    };
    RsNeedsDropTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_test(call.string(0)?, before_code);
    Ok(())
}

fn rainbow_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let flag = |index: usize, name: &str, default: bool| match call
        .named(name)
        .or_else(|| call.positional().get(index).copied())
    {
        Some(arg) => arg
            .as_bool()
            .ok_or_else(|| Unsupported::new(format!("`checkRainbow` has a non-literal `{name}`"))),
        None => Ok(default),
    };
    RsRainbowVisitorTestBase::with_base(ctx.base()).check_rainbow(
        call.string(0)?,
        flag(1, "isRainbowOn", true)?,
        flag(2, "withColor", false)?,
    );
    Ok(())
}

fn ty_trait_object_region_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsTyTraitObjectRegionTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_test(ctx.call.string(0)?);
    Ok(())
}

fn completion_sorting_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let non_literal = || Unsupported::new("`doTest` has non-literal expected items");
    let expected = match call.positional().get(1) {
        Some(Arg::Call { callee, args }) if callee == "listOf" => args
            .iter()
            .map(|arg| match arg {
                Arg::Pair { first, second } => first
                    .symbol_name()
                    .zip(second.as_str())
                    .ok_or_else(non_literal),
                _ => Err(non_literal()),
            })
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err(non_literal()),
    };
    RsCompletionSortingTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_test(call.string(0)?, &expected);
    Ok(())
}

/// `MirDataflowTestBase.doTest(code, mir)`.
fn mir_dataflow_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let analysis = match ctx.file.class.as_str() {
        "MaybeUninitializedPlacesTest" => MirDataflowAnalysis::MaybeUninitializedPlaces,
        "BorrowsTest" => MirDataflowAnalysis::Borrows,
        class => {
            return Err(Unsupported::new(format!(
                "no dataflow analysis for `{class}`"
            )));
        }
    };
    MirDataflowTestBase::new(analysis)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_test(ctx.call.string(0)?, ctx.call.string(1)?);
    Ok(())
}

fn control_flow_graph_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsControlFlowGraphTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .test_cfg(ctx.call.string(0)?, ctx.call.string(1)?);
    Ok(())
}

/// `RsMacroGraphBuilderTest.check(code, expectedIndented)`.
fn macro_graph_builder_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsMacroGraphBuilderTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check(ctx.call.string(0)?, ctx.call.string(1)?);
    Ok(())
}

/// `RsMacroGraphWalkerTest.check(code, hashSetOf(FragmentKind.Expr, ...))`.
fn macro_graph_walker_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let non_literal = || Unsupported::new("`check` has non-literal expected fragment kinds");
    let expected = match call.positional().get(1) {
        Some(Arg::Call { callee, args }) if callee == "hashSetOf" || callee == "setOf" => args
            .iter()
            .map(|arg| arg.symbol_name().ok_or_else(non_literal))
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err(non_literal()),
    };
    RsMacroGraphWalkerTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check(call.string(0)?, &expected);
    Ok(())
}

/// `RsPostfixTemplateTest(postfixTemplateClass, postfixTemplateName)`: the template class and
/// name passed to the constructor.
fn postfix_template_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let (template_class, template_name) = match ctx.file.base_class_args.as_slice() {
        [class @ Arg::Symbol { .. }, rest @ ..] if rest.len() <= 1 => {
            let class = class.symbol_name().expect("invariant: a symbol has a name");
            let name = match rest.first() {
                Some(name) => Some(name.as_str().ok_or_else(|| {
                    Unsupported::new("postfix template name is not a string literal")
                })?),
                None => None,
            };
            (class, name)
        }
        _ => {
            return Err(Unsupported::new(
                "postfix template class is not a constructor argument",
            ));
        }
    };
    let check_syntax_errors = |index: usize| -> Result<bool, Unsupported> {
        let arg = call
            .named("checkSyntaxErrors")
            .or_else(|| call.positional().get(index).copied());
        match arg {
            Some(arg) => arg
                .as_bool()
                .ok_or_else(|| Unsupported::new("`checkSyntaxErrors` is not a boolean literal")),
            None => Ok(true),
        }
    };
    let base = RsPostfixTemplateTestBase::new(template_class, template_name)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    match call.callee.as_str() {
        "doTest" => base.do_test(call.string(0)?, call.string(1)?, check_syntax_errors(2)?),
        "doTestWithLiveTemplate" => base.do_test_with_live_template(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
            check_syntax_errors(3)?,
        ),
        "doTestNotApplicable" => base.do_test_not_applicable(call.string(0)?),
        other => {
            return Err(Unsupported::new(format!(
                "no postfix template driver for `{other}`"
            )));
        }
    }
    Ok(())
}

fn intention_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let intention = ctx
        .file
        .base_class_symbols()
        .first()
        .copied()
        .ok_or_else(|| Unsupported::new("intention class is not a constructor argument"))?;
    let file_name = if call.defined_in.as_deref() == Some("CargoTomlIntentionTestBase") {
        "Cargo.toml"
    } else {
        let index = match call.callee.as_str() {
            "doAvailableTest" | "doAvailableTestWithLiveTemplate" => Some(3),
            "doAvailableSymmetricTest" | "doTest" | "checkAutoImportVariantsByText" => None,
            _ => Some(1),
        };
        match call
            .named("fileName")
            .or_else(|| index.and_then(|index| call.positional().get(index).copied()))
        {
            Some(arg) => arg
                .as_str()
                .ok_or_else(|| Unsupported::new(format!("non-literal `fileName`: {arg:?}")))?,
            None => "main.rs",
        }
    };
    let base = RsIntentionTestBase::new(intention)
        .in_file(file_name)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    match call.callee.as_str() {
        "doAvailableTest" => base.do_available_test_with_preview(
            call.string(0)?,
            call.string(1)?,
            call.named("preview")
                .or_else(|| call.positional().get(2).copied())
                .and_then(Arg::as_str),
        ),
        "doAvailableSymmetricTest" => {
            base.do_available_symmetric_test(call.string(0)?, call.string(1)?)
        }
        "doAvailableTestWithLiveTemplate" => base.do_available_test_with_live_template(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
        ),
        "doUnavailableTest" => base.do_unavailable_test(call.string(0)?),
        "checkAutoImportVariantsByText" => {
            let expected_elements = call
                .positional()
                .get(1)
                .and_then(|it| it.as_strings())
                .ok_or_else(|| Unsupported::new("the expected elements are not literal"))?;
            base.check_auto_import_variants_by_text(call.string(0)?, &expected_elements)
        }
        "doTest" if intention == "AddFmtStringArgumentIntention" => {
            let fragment_text = match call
                .named("fragmentText")
                .or_else(|| call.positional().get(2).copied())
            {
                Some(arg) => arg.as_str().ok_or_else(|| {
                    Unsupported::new(format!("non-literal `fragmentText`: {arg:?}"))
                })?,
                None => "x",
            };
            base.do_add_fmt_string_argument_test(call.string(0)?, call.string(1)?, fragment_text)
        }
        "doTest" if intention == "ToggleFeatureIntention" => {
            base.do_toggle_feature_test(call.string(0)?, call.string(1)?, feature_state(call, 2)?)
        }
        "checkAvailableInSelectionOnly" => base.check_available_in_selection_only(call.string(0)?),
        "doAvailableTestWithFileTreeComplete" => {
            base.do_available_test_with_file_tree(call.string(0)?, call.string(1)?)
        }
        other => {
            return Err(Unsupported::new(format!(
                "no intention driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// The `index`-th positional argument as a `FeatureState` constant.
fn feature_state(call: &Call, index: usize) -> Result<FeatureState, Unsupported> {
    match call.positional().get(index).and_then(|it| it.symbol_name()) {
        Some("Enabled") => Ok(FeatureState::Enabled),
        Some("Disabled") => Ok(FeatureState::Disabled),
        _ => Err(Unsupported::new(format!(
            "`{}` needs a `FeatureState` argument #{index}",
            call.callee
        ))),
    }
}

/// The completion test base of the class, `RsCompletionTestBase(defaultFileName)`.
pub fn completion_base(ctx: &DriverContext<'_>) -> RsCompletionTestBase {
    let file_name = match ctx.file.base_classes.first() {
        Some(base) if base == "RsCompletionTestBase" => {
            ctx.file.base_class_strings().first().copied()
        }
        _ => None,
    };
    RsCompletionTestBase::with_file_name(file_name.unwrap_or("main.rs"))
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
}

fn completion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = completion_base(ctx);
    let variants = |index: usize| -> Result<Vec<&str>, Unsupported> {
        call.positional()
            .get(index)
            .and_then(|it| it.as_strings())
            .ok_or_else(|| Unsupported::new("completion variants are not literal"))
    };
    match call.callee.as_str() {
        "doSingleCompletion" => base.do_single_completion(call.string(0)?, call.string(1)?),
        "doSingleAttributeCompletion" => {
            base.do_single_attribute_completion(call.string(0)?, call.string(1)?)
        }
        "checkAttributeCompletionByFileTree" => {
            base.check_attribute_completion_by_tree(&variants(0)?, call.string(1)?)
        }
        "doSingleCompletionByFileTree" => base.do_single_completion_by_tree(
            &file_tree_from_text(call.string(0)?),
            call.string(1)?,
            true,
        ),
        "doFirstCompletion" => base.do_first_completion(call.string(0)?, call.string(1)?),
        "checkSingleCompletion" => base.check_single_completion(call.string(0)?, call.string(1)?),
        "checkNoCompletion" => base.check_no_completion(call.string(0)?),
        "checkNoCompletionByFileTree" => {
            base.check_no_completion_by_tree(&file_tree_from_text(call.string(0)?))
        }
        "checkContainsCompletion" => base.check_contains_completion(&variants(0)?, call.string(1)?),
        "checkContainsCompletionByFileTree" => base.check_contains_completion_by_tree(
            &variants(0)?,
            &file_tree_from_text(call.string(1)?),
        ),
        "checkNotContainsCompletion" => {
            base.check_not_contains_completion(&variants(0)?, call.string(1)?)
        }
        "checkContainsCompletionPrefixes" => {
            base.check_contains_completion_prefixes(&variants(0)?, call.string(1)?)
        }
        "doSingleCompletionWithLiveTemplate" => base.do_single_completion_with_live_template(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
        ),
        "checkCompletion"
            if call.defined_in.as_deref() == Some("RsKeywordCompletionContributorTest")
                && matches!(call.positional().first(), Some(Arg::Call { .. })) =>
        {
            let before = call.string(1)?;
            let after = call.string(2)?;
            for lookup_string in variants(0)? {
                base.check_completion(
                    lookup_string,
                    before,
                    &after.replace("/*lookup*/", lookup_string),
                    '\n',
                );
            }
        }
        "checkCompletionWithLiveTemplate" => base.check_completion_with_live_template(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
            call.string(3)?,
        ),
        "checkCompletion" => base.check_completion(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
            completion_char(call, 3)?,
        ),
        other => {
            return Err(Unsupported::new(format!(
                "no completion driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// The `completionChar` argument of a completion helper, `'\n'` by default.
fn completion_char(call: &Call, index: usize) -> Result<char, Unsupported> {
    match call
        .named("completionChar")
        .or_else(|| call.positional().get(index).copied())
    {
        Some(arg) => arg
            .as_char()
            .ok_or_else(|| Unsupported::new(format!("non-literal `completionChar`: {arg:?}"))),
        None => Ok('\n'),
    }
}

/// `RsImplForCompletionTest.checkCompletionInDumbModeOnly(lookupString, before, after,
/// completionChar)`. The class runs once per `runInMode` parameter (`SMART`, `DUMB`); the
/// completion must apply in dumb mode and must not be offered in smart mode.
fn completion_in_dumb_mode_only_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let (lookup_string, before, after) = (call.string(0)?, call.string(1)?, call.string(2)?);
    let completion_char = completion_char(call, 3)?;
    for run_in_dumb_mode in [false, true] {
        let mut config = ctx.config.clone();
        config.dumb_mode = Some(config.dumb_mode.unwrap_or(run_in_dumb_mode));
        let base = completion_base(&DriverContext {
            runner: ctx.runner,
            file: ctx.file,
            method: ctx.method,
            call,
            config,
        });
        if run_in_dumb_mode {
            base.check_completion(lookup_string, before, after, completion_char);
        } else {
            base.check_not_contains_completion(&[lookup_string], before);
        }
    }
    Ok(())
}

/// `RsPrimitiveTypeCompletionTest.doTest(text)`: completion contains every integer and float
/// type, `bool`, `str` and `char`.
fn primitive_type_completion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let names: Vec<&str> = TyInteger::VALUES
        .into_iter()
        .map(TyPrimitive::Integer)
        .chain(TyFloat::VALUES.into_iter().map(TyPrimitive::Float))
        .chain([TyPrimitive::Bool, TyPrimitive::Str, TyPrimitive::Char])
        .map(TyPrimitive::name)
        .collect();
    completion_base(ctx).check_contains_completion(&names, ctx.call.string(0)?);
    Ok(())
}

/// `RsFragmentSpecifierCompletionTest.checkContains(text)` and `checkNotContains(text)`: the
/// completion variants contain all or none of the fragment specifiers (`FragmentKind.kinds`).
fn fragment_specifier_completion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let kinds: Vec<&str> = FragmentKind::kinds().collect();
    let base = completion_base(ctx);
    match ctx.call.callee.as_str() {
        "checkContains" => base.check_contains_completion(&kinds, ctx.call.string(0)?),
        "checkNotContains" => base.check_not_contains_completion(&kinds, ctx.call.string(0)?),
        other => {
            return Err(Unsupported::new(format!(
                "no fragment specifier completion driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `RsLambdaExprCompletionTest.doTest(before, after)` and
/// `doTestWithTemplate(before, toType, after)`: completes the lambda variant `|| {}` with `\n`.
fn lambda_expr_completion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = completion_base(ctx);
    let check_completion = |fixture: &mut crate::fixture::TestFixture| {
        RsCompletionTestBase::complete_and_select_presentable(fixture, "|| {}", '\n');
    };
    match call.callee.as_str() {
        "doTest" => {
            let before = trim_indent(call.string(0)?);
            let after = trim_indent(call.string(1)?);
            base.run(|fixture| {
                check_by_text(fixture, &before, &after, "main.rs", check_completion);
            });
        }
        "doTestWithTemplate" => {
            let before = trim_indent(call.string(0)?);
            let to_type = call.string(1)?;
            let after = trim_indent(call.string(2)?);
            base.run(|fixture| {
                check_by_text_with_live_template(
                    fixture,
                    &before,
                    &after,
                    to_type,
                    "main.rs",
                    check_completion,
                );
            });
        }
        other => {
            return Err(Unsupported::new(format!(
                "no lambda completion driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `RsConsoleFoldingTestBase.doFoldingTest(tree, text)`.
fn console_folding_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsConsoleFoldingTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_folding_test(ctx.call.string(0)?, ctx.call.string(1)?);
    Ok(())
}

/// `RsConsoleCompletionTestBase.checkContainsCompletion(*commands, variants)` and
/// `checkSingleCompletion(previousCommands, lastCommandBefore, lastCommandAfter)`. The base
/// class is annotated with `@ProjectDescriptor(WithStdlibRustProjectDescriptor::class)`.
fn console_completion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let mut config = ctx.config.clone();
    let has_descriptor = ctx
        .file
        .class_annotations
        .iter()
        .chain(&ctx.method.annotations)
        .any(|it| it.name == "ProjectDescriptor");
    if !has_descriptor {
        config.descriptor = ProjectDescriptor::WithStdlib;
    }
    let base = RsConsoleCompletionTestBase::new()
        .with_config(config)
        .named(&ctx.method.name);
    match call.callee.as_str() {
        "checkContainsCompletion" => {
            let commands = call
                .positional()
                .into_iter()
                .map(|it| {
                    it.as_str()
                        .ok_or_else(|| Unsupported::new("console commands are not literal"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let variants = call
                .named("variants")
                .and_then(Arg::as_strings)
                .ok_or_else(|| Unsupported::new("completion variants are not literal"))?;
            if commands.is_empty() {
                return Err(Unsupported::new(
                    "`checkContainsCompletion` without commands",
                ));
            }
            base.check_contains_completion(&commands, &variants);
        }
        "checkSingleCompletion" => {
            base.check_single_completion(call.string(0)?, call.string(1)?, call.string(2)?)
        }
        other => {
            return Err(Unsupported::new(format!(
                "no console completion driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `RsCodeFragmentCompletionTestBase.checkContainsCompletion(context, fragment, variant)` and
/// `checkNotContainsCompletion(context, fragment, variant)`; the subclasses pass the
/// constructor of their code fragments to the base class.
fn code_fragment_completion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let constructor = ctx
        .file
        .base_class_args
        .first()
        .and_then(Arg::as_code)
        .and_then(|it| it.trim().strip_prefix("::"))
        .ok_or_else(|| Unsupported::new("the fragment constructor is not a reference"))?;
    let call = ctx.call;
    let base = RsCodeFragmentCompletionTestBase::new(constructor)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    let (context, fragment, variant) = (call.string(0)?, call.string(1)?, call.string(2)?);
    match call.callee.as_str() {
        "checkContainsCompletion" => base.check_contains_completion(context, fragment, variant),
        "checkNotContainsCompletion" => {
            base.check_not_contains_completion(context, fragment, variant)
        }
        other => {
            return Err(Unsupported::new(format!(
                "no code fragment completion driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// The mock dialog answers of `RsExtractFunctionTest.doTest(code, expected, name, pub,
/// noSelected, mutabilityOverride)`.
fn extract_function_answers(call: &Call) -> Result<ExtractFunctionAnswers, Unsupported> {
    let bad = |what: &str| Unsupported::new(format!("`doTest` has a non-literal `{what}`"));
    let positional = call.positional();
    let public = match call.named("pub").or_else(|| positional.get(3).copied()) {
        Some(arg) => arg.as_bool().ok_or_else(|| bad("pub"))?,
        None => false,
    };
    let no_selected = match call
        .named("noSelected")
        .or_else(|| positional.get(4).copied())
    {
        Some(arg) => arg
            .as_strings()
            .ok_or_else(|| bad("noSelected"))?
            .into_iter()
            .map(str::to_owned)
            .collect(),
        None => Vec::new(),
    };
    let mutability_override = match call
        .named("mutabilityOverride")
        .or_else(|| positional.get(5).copied())
    {
        Some(Arg::Call { callee, args }) if callee == "mapOf" => args
            .iter()
            .map(|it| match it {
                Arg::Pair { first, second } => {
                    Some((first.as_str()?.to_owned(), second.as_bool()?))
                }
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| bad("mutabilityOverride"))?,
        Some(_) => return Err(bad("mutabilityOverride")),
        None => Vec::new(),
    };
    Ok(ExtractFunctionAnswers {
        name: call.string(2)?.to_owned(),
        public,
        no_selected,
        mutability_override,
    })
}

fn rename_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = RsRenameTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    let new_name = call.string(0)?;
    match call.callee.as_str() {
        "doTest" => base.do_test(new_name, call.string(1)?, call.string(2)?),
        "doTestByFileTree" => base.do_test_by_file_tree(new_name, call.string(1)?, call.string(2)?),
        "doTestWithConflicts" => {
            let conflicts = call
                .positional()
                .get(2)
                .and_then(|it| it.as_strings())
                .ok_or_else(|| {
                    Unsupported::new("`doTestWithConflicts` has non-literal conflicts")
                })?;
            base.do_test_with_conflicts(new_name, call.string(1)?, &conflicts)
        }
        other => return Err(Unsupported::new(format!("no rename driver for `{other}`"))),
    }
    Ok(())
}

/// The `mode` of `RsInlineValueTest.doTest`, `InlineAllAndRemoveOriginal` by default.
fn inline_value_mode(call: &Call) -> Result<InlineValueMode, Unsupported> {
    let Some(mode) = call
        .named("mode")
        .or_else(|| call.positional().get(2).copied())
    else {
        return Ok(InlineValueMode::InlineAllAndRemoveOriginal);
    };
    match mode.symbol_name() {
        Some("InlineThisOnly") => Ok(InlineValueMode::InlineThisOnly),
        Some("InlineAllAndKeepOriginal") => Ok(InlineValueMode::InlineAllAndKeepOriginal),
        Some("InlineAllAndRemoveOriginal") => Ok(InlineValueMode::InlineAllAndRemoveOriginal),
        _ => Err(Unsupported::new(format!(
            "unknown inline value mode `{mode:?}`"
        ))),
    }
}

/// `doComplexTest(before)` of `RsAngleBraceTypedHandlerTest` and
/// `RsAttributeParenthesisTypedHandlerTest`: types `open` and deletes it again, both at the top
/// level and inside an item (where `close` is paired), and inside a string literal and comment
/// (where it is not).
fn pair_complex_test(base: &RsTypingTestBase, before: &str, open: char, close: char) {
    let type_delete = |before: &str, after: &str, surroundings: &str| {
        let before = surroundings.replace("<code>", before);
        let after = surroundings.replace("<code>", after);
        base.do_test_by_text(&before, &after, open);
        base.do_test_by_text(&after, &before, '\u{8}');
    };
    let with_close = before.replace("<caret>", &format!("{open}<caret>{close}"));
    type_delete(before, &with_close, "<code>");
    type_delete(before, &with_close, "mod Foo { <code> }");
    let without_close = before.replace("<caret>", &format!("{open}<caret>"));
    type_delete(before, &without_close, r#"fn main() { let _ = "<code>" }"#);
    type_delete(before, &without_close, "fn main() { /* <code> */ }");
}

fn editing_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let config = ctx.config.clone();
    let name = ctx.method.name.as_str();
    let class_is = |class: &str| ctx.file.class_chain().any(|it| it == class);
    match call.callee.as_str() {
        "doTest" if class_is("RsInlineTestBase") => RsInlineTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?),
        "doUnavailableTest" if class_is("RsInlineTestBase") => RsInlineTestBase::new()
            .with_config(config)
            .named(name)
            .do_unavailable_test(call.string(0)?),
        "expectError" if class_is("RsInlineTestBase") => {
            let exception = call
                .type_args
                .first()
                .map(|it| it.rsplit('.').next().unwrap_or(it));
            if exception != Some("RefactoringErrorHintException") {
                return Err(Unsupported::new(format!(
                    "`expectError` with exception {exception:?}"
                )));
            }
            RsInlineTestBase::new()
                .with_config(config)
                .named(name)
                .expect_error(call.string(0)?)
        }
        "doTest" if class_is("RsInlineValueTest") => RsInlineValueTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?, inline_value_mode(call)?),
        "checkError" if class_is("RsInlineValueTest") => RsInlineValueTestBase::new()
            .with_config(config)
            .named(name)
            .check_error(call.string(0)?, call.string(1)?),
        "doTest" if class_is("RsExtractFunctionTest") => RsExtractFunctionTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(
                call.string(0)?,
                call.string(1)?,
                &extract_function_answers(call)?,
            ),
        "doTest" if class_is("RsMoveTopLevelItemsTestBase") => RsMoveTopLevelItemsTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?),
        "doTestCreateFile" if class_is("RsMoveTopLevelItemsTestBase") => {
            RsMoveTopLevelItemsTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_create_file(call.string(0)?, call.string(1)?, call.string(2)?)
        }
        "doTestConflictsError" if class_is("RsMoveTopLevelItemsTestBase") => {
            RsMoveTopLevelItemsTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_conflicts_error(call.string(0)?)
        }
        "doTestNoConflicts" if class_is("RsMoveTopLevelItemsTestBase") => {
            RsMoveTopLevelItemsTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_no_conflicts(call.string(0)?)
        }
        "doTest" if class_is("ImplementMembersHandlerTest") => {
            let chooser = implement_member_selections(call)?;
            RsImplementMembersTestBase::new()
                .with_config(config)
                .named(name)
                .do_test(call.string(0)?, &chooser, call.string(2)?)
        }
        "doTest" if class_is("RsGenerateBaseTest") => {
            let chooser = struct_member_selections(call)?;
            generate_base(ctx)?.with_config(config).named(name).do_test(
                call.string(0)?,
                &chooser,
                call.string(2)?,
            )
        }
        "doUnavailableTest" if class_is("RsGenerateBaseTest") => generate_base(ctx)?
            .with_config(config)
            .named(name)
            .do_unavailable_test(call.string(0)?),
        "doTest" if class_is("RsJoinLinesHandlerTestBase") => RsJoinLinesHandlerTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?),
        "doTest" if class_is("RsSmartEnterProcessorTest") => RsSmartEnterProcessorTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?),
        "doTestRaw" => RsJoinLinesHandlerTestBase::new()
            .with_config(config)
            .named(name)
            .do_test_raw(call.string(0)?, call.string(1)?),
        "doTest" | "doTestNotApplicable" if class_is("RsSurrounderTestBase") => {
            let surrounder = ctx
                .file
                .base_class_args
                .first()
                .and_then(|it| match it {
                    Arg::Call { callee, .. } => Some(callee.as_str()),
                    other => other.symbol_name(),
                })
                .ok_or_else(|| Unsupported::new("surrounder is not a constructor argument"))?;
            let base = RsSurrounderTestBase::new(surrounder)
                .with_config(config)
                .named(name);
            if call.callee == "doTestNotApplicable" {
                base.do_test_not_applicable(call.string(0)?)
            } else {
                base.do_test(call.string(0)?, call.string(1)?)
            }
        }
        "doTestByText" if class_is("RsTypingTestBase") => {
            let c = call
                .positional()
                .get(2)
                .and_then(|it| it.as_char())
                .unwrap_or('\n');
            RsTypingTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_by_text(call.string(0)?, call.string(1)?, c)
        }
        "doTest" if class_is("RsRawLiteralHashesBalancerTest") => {
            let (before, after) = (call.string(0)?, call.string(1)?);
            let base = RsTypingTestBase::new().with_config(config).named(name);
            base.do_test_by_text(before, after, '#');
            base.do_test_by_text(after, before, '\u{8}');
        }
        "doComplexTest" if class_is("RsAngleBraceTypedHandlerTest") => pair_complex_test(
            &RsTypingTestBase::new().with_config(config).named(name),
            call.string(0)?,
            '<',
            '>',
        ),
        "doComplexTest" if class_is("RsAttributeParenthesisTypedHandlerTest") => pair_complex_test(
            &RsTypingTestBase::new().with_config(config).named(name),
            call.string(0)?,
            '(',
            ')',
        ),
        "doTest" if class_is("RsBraceMatcherTest") => {
            let c = call
                .positional()
                .get(1)
                .and_then(|it| it.as_char())
                .ok_or_else(|| Unsupported::new("`doTest` has a non-literal typed char"))?;
            RsTypingTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_type_verbatim(call.string(0)?, c, call.string(2)?)
        }
        "doMatch" if class_is("RsBraceMatcherTest") => RsTypingTestBase::new()
            .with_config(config)
            .named(name)
            .do_match(call.string(0)?, call.string(1)?),
        "noMatch" if class_is("RsBraceMatcherTest") => RsTypingTestBase::new()
            .with_config(config)
            .named(name)
            .do_no_match(call.string(0)?),
        "doDoctestTestByText" if class_is("RsEnterInLineCommentHandlerTest") => {
            RsTypingTestBase::new()
                .with_config(config)
                .named(name)
                .do_doctest_test_by_text(call.string(0)?, call.string(1)?)
        }
        "doTest" if class_is("RsEnterInStringLiteralHandlerTest") => RsTypingTestBase::new()
            .with_config(config)
            .named(name)
            .do_test_enter_with_caret(call.string(0)?, call.string(1)?),
        "doTest" if call.defined_in.as_deref() == Some("RsTypingTestBase") => {
            let data_path = ctx
                .file
                .overridden_string_property("dataPath")
                .ok_or_else(|| Unsupported::new("`doTest` without a literal `dataPath`"))?;
            let c = match call.positional().first() {
                Some(arg) => arg
                    .as_char()
                    .ok_or_else(|| Unsupported::new("`doTest` has a non-literal typed char"))?,
                None => '\n',
            };
            RsTypingTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_by_file(&data_path, name, c)
        }
        "doTestByText" if class_is("CargoTomlLineMarkerProviderTestBase") => {
            CargoTomlLineMarkerProviderTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_by_text(call.string(0)?)
        }
        "doTest" if class_is("CargoExecutableRunLineMarkerContributorTest") => {
            RsLineMarkerProviderTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_from_file(call.string(0)?, call.string(1)?)
        }
        "doTest" if class_is("CargoFeatureLineMarkerProviderTest") => {
            RsLineMarkerProviderTestBase::new()
                .with_config(config)
                .named(name)
                .do_cargo_feature_toggle_test(call.string(0)?, call.string(1)?)
        }
        "doTest" if class_is("RsMethodLineSeparatorProviderTest") => {
            let show_method_separator = match call
                .named("showMethodSeparator")
                .or_else(|| call.positional().get(1).copied())
            {
                Some(arg) => arg.as_bool().ok_or_else(|| {
                    Unsupported::new("`doTest` has a non-literal `showMethodSeparator`")
                })?,
                None => true,
            };
            RsLineMarkerProviderTestBase::new()
                .with_config(config)
                .named(name)
                .do_method_separator_test(call.string(0)?, show_method_separator)
        }
        "doTestByText" if class_is("RsLineMarkerProviderTestBase") => {
            RsLineMarkerProviderTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_by_text(call.string(0)?)
        }
        "doTest" if class_is("RsItemUpDownMoverTest") => RsStatementUpDownMoverTestBase::new()
            .with_config(config)
            .named(name)
            .do_item_test(call.string(0)?, call.string(1)?),
        "moveDown" | "moveUp" | "moveDownAndBackUp" => {
            let base = RsStatementUpDownMoverTestBase::new()
                .with_config(config)
                .named(name);
            let before = call.string(0)?;
            let after = call.optional_string(1).unwrap_or(before);
            match call.callee.as_str() {
                "moveDown" => base.move_down(before, after),
                "moveUp" => base.move_up(before, after),
                _ => base.move_down_and_back_up(before, after),
            }
        }
        "doTextTest" => RsFormatterTestBase::new()
            .with_config(config)
            .named(name)
            .do_text_test(call.string(0)?, call.string(1)?),
        "checkNotChanged" => RsFormatterTestBase::new()
            .with_config(config)
            .named(name)
            .check_not_changed(call.string(0)?),
        "doTest" if class_is("RsFormatterTestBase") && call.positional().is_empty() => {
            let base_path = ctx
                .file
                .overridden_string_function("getBasePath")
                .unwrap_or(dirs::FORMATTER);
            RsFormatterTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_in(base_path, name)
        }
        "checkByText" if class_is("RsInlayTypeHintsTestBase") => {
            let kind = match ctx.file.base_class_symbols().as_slice() {
                ["RsInlayTypeHintsProvider"] => InlayHintKind::Type,
                ["RsChainMethodTypeHintsProvider"] => InlayHintKind::Chaining,
                ["RsInlayValueHintsProvider"] => InlayHintKind::Other,
                symbols => {
                    return Err(Unsupported::new(format!(
                        "no inlay hints provider for {symbols:?}"
                    )));
                }
            };
            RsInlayHintsTestBase::new(kind)
                .with_config(config)
                .named(name)
                .check_by_text(call.string(0)?)
        }
        "doTest" if class_is("RsChainMethodTypeHintsProviderTest") => {
            let show_same_consecutive_types = match call
                .named("showSameConsecutiveTypes")
                .or_else(|| call.positional().get(1).copied())
            {
                Some(arg) => arg.as_bool().ok_or_else(|| {
                    Unsupported::new("`showSameConsecutiveTypes` is not a boolean literal")
                })?,
                None => true,
            };
            RsInlayHintsTestBase::new(rover_ide::framework::InlayHintKind::Chaining)
                .with_config(config)
                .named(name)
                .check_chain_method_hints(call.string(0)?, show_same_consecutive_types)
        }
        "checkByText" if class_is("RsInlayParameterHintsProviderTest") => {
            let smart = match call
                .named("smart")
                .or_else(|| call.positional().get(1).copied())
            {
                Some(arg) => arg
                    .as_bool()
                    .ok_or_else(|| Unsupported::new("`smart` is not a boolean literal"))?,
                None => true,
            };
            RsInlayParameterHintsTestBase::new()
                .with_config(config)
                .named(name)
                .check_by_text(call.string(0)?, smart)
        }
        other => return Err(Unsupported::new(format!("no editing driver for `{other}`"))),
    }
    Ok(())
}

/// The `listOf(ImplementMemberSelection(member, byDefault, isSelected = byDefault), ...)`
/// argument of `ImplementMembersHandlerTest.doTest`.
fn implement_member_selections(call: &Call) -> Result<Vec<ImplementMemberSelection>, Unsupported> {
    let not_literal = || Unsupported::new("the member chooser rows are not literal");
    let Some(Arg::Call { callee, args }) = call.positional().get(1).copied() else {
        return Err(not_literal());
    };
    if !matches!(callee.as_str(), "listOf" | "emptyList") {
        return Err(not_literal());
    }
    args.iter()
        .map(|row| {
            let Arg::Call { callee, args } = row else {
                return Err(not_literal());
            };
            if callee != "ImplementMemberSelection" {
                return Err(not_literal());
            }
            let mut member = None;
            let mut by_default = None;
            let mut is_selected = None;
            let mut position = 0;
            for arg in args {
                let (slot, value) = match arg {
                    Arg::Named { name, value } => (name.as_str(), value.as_ref()),
                    value => {
                        position += 1;
                        match position {
                            1 => ("member", value),
                            2 => ("byDefault", value),
                            3 => ("isSelected", value),
                            _ => return Err(not_literal()),
                        }
                    }
                };
                match slot {
                    "member" => member = Some(value.as_str().ok_or_else(not_literal)?),
                    "byDefault" => by_default = Some(value.as_bool().ok_or_else(not_literal)?),
                    "isSelected" => is_selected = Some(value.as_bool().ok_or_else(not_literal)?),
                    _ => return Err(not_literal()),
                }
            }
            let (Some(member), Some(by_default)) = (member, by_default) else {
                return Err(not_literal());
            };
            Ok(ImplementMemberSelection::new(member, by_default)
                .selected(is_selected.unwrap_or(by_default)))
        })
        .collect()
}

/// `RsGenerateBaseTest` with the `generateId` the class overrides.
fn generate_base(ctx: &DriverContext<'_>) -> Result<RsGenerateBaseTest, Unsupported> {
    let generate_id = ctx
        .file
        .overridden_string_property("generateId")
        .ok_or_else(|| Unsupported::new("`generateId` is not a string literal"))?;
    Ok(RsGenerateBaseTest::new(&generate_id))
}

/// The `listOf(MemberSelection(member, isSelected = true), ...)` argument of
/// `RsGenerateBaseTest.doTest`.
fn struct_member_selections(call: &Call) -> Result<Vec<StructMemberSelection>, Unsupported> {
    let not_literal = || Unsupported::new("the member chooser rows are not literal");
    let Some(Arg::Call { callee, args }) = call.positional().get(1).copied() else {
        return Err(not_literal());
    };
    if !matches!(callee.as_str(), "listOf" | "emptyList") {
        return Err(not_literal());
    }
    args.iter()
        .map(|row| {
            let Arg::Call { callee, args } = row else {
                return Err(not_literal());
            };
            if callee != "MemberSelection" {
                return Err(not_literal());
            }
            let mut member = None;
            let mut is_selected = None;
            let mut position = 0;
            for arg in args {
                let (slot, value) = match arg {
                    Arg::Named { name, value } => (name.as_str(), value.as_ref()),
                    value => {
                        position += 1;
                        match position {
                            1 => ("member", value),
                            2 => ("isSelected", value),
                            _ => return Err(not_literal()),
                        }
                    }
                };
                match slot {
                    "member" => member = Some(value.as_str().ok_or_else(not_literal)?),
                    "isSelected" => is_selected = Some(value.as_bool().ok_or_else(not_literal)?),
                    _ => return Err(not_literal()),
                }
            }
            let member = member.ok_or_else(not_literal)?;
            Ok(StructMemberSelection::new(
                member,
                is_selected.unwrap_or(true),
            ))
        })
        .collect()
}

/// `CargoCrateDocLineMarkerProviderTest.doTest(source, vararg expectedUrls)` and
/// `doCustomUrlTest(source, docBaseUrl, vararg expectedUrls)`.
fn cargo_crate_doc_line_marker_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let strings = |from: usize| -> Result<Vec<&str>, Unsupported> {
        call.positional()
            .into_iter()
            .skip(from)
            .map(|it| {
                it.as_str().ok_or_else(|| {
                    Unsupported::new(format!("`{}` needs string arguments", call.callee))
                })
            })
            .collect()
    };
    let base = CargoTomlLineMarkerProviderTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    match call.callee.as_str() {
        "doTest" => base.do_crate_doc_test(call.string(0)?, &strings(1)?),
        "doCustomUrlTest" => {
            base.do_crate_doc_custom_url_test(call.string(0)?, call.string(1)?, &strings(2)?)
        }
        other => return Err(Unsupported::new(format!("unknown helper `{other}`"))),
    }
    Ok(())
}

/// `RsImplsLineMarkerProviderTest.doPopupTest(code, vararg expectedItems)`.
fn impls_line_marker_popup_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let expected_items = call
        .positional()
        .into_iter()
        .skip(1)
        .map(|it| {
            it.as_str()
                .ok_or_else(|| Unsupported::new("`doPopupTest` needs string arguments"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    RsLineMarkerProviderTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_popup_test(call.string(0)?, &expected_items);
    Ok(())
}

fn presentation_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let config = ctx.config.clone();
    let name = ctx.method.name.as_str();
    match (ctx.file.class.as_str(), call.callee.as_str()) {
        ("RsQuickDocumentationTest", "doTest") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.optional_string(1)),
        ("RsQuickDocumentationTest", "doTestRegex") if call.positional().len() == 2 => {
            RsDocumentationTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_regex(call.string(0)?, call.string(1)?)
        }
        ("RsCodeHighlightingInQuickDocumentationTest", "doTest") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_highlighted_test(call.string(0)?, call.string(1)?),
        (_, "doUrlTestByText") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_url_test_by_text(call.string(0)?, call.optional_string(1)),
        (_, "doUrlTestByFileTree") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_url_test_by_file_tree(call.string(0)?, call.optional_string(1)),
        ("RsExternalDocUrlTest", "doCustomUrlTestByFileTree") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_custom_url_test_by_file_tree(call.string(0)?, call.string(1)?, call.string(2)?),
        ("RsRenderedDocumentationTest", "doTest") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_rendered_test(call.string(0)?, call.optional_string(1)),
        ("RsResolveLinkTest", "doTest") => RsResolveLinkTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?),
        ("RsStdlibResolveLinkTest", "doTest") => {
            let context = match call.positional().get(3) {
                None => DocLinkContext::NamedElement,
                Some(arg) => match arg.as_code() {
                    Some("RsNamedElement::class.java") => DocLinkContext::NamedElement,
                    Some("PsiElement::class.java") => DocLinkContext::Leaf,
                    _ => {
                        return Err(Unsupported::new(format!(
                            "unsupported `doTest` PSI class {arg:?}"
                        )));
                    }
                },
            };
            RsStdlibResolveLinkTestBase::new()
                .with_config(config)
                .named(name)
                .do_test(
                    call.string(0)?,
                    call.string(1)?,
                    call.optional_string(2)
                        .unwrap_or(RsStdlibResolveLinkTestBase::DEFAULT_TEXT),
                    context,
                )
        }
        ("RsQuickDefinitionTest", "doTest") => RsQuickDefinitionTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?),
        ("RsQuickNavigationInfoTest", "doTest") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_quick_navigation_test(call.string(0)?, call.string(1)?),
        ("RsHighlightExitPointsHandlerFactoryTest", "doTest") => {
            let usages = (1..call.positional().len())
                .map(|index| call.string(index))
                .collect::<Result<Vec<_>, _>>()?;
            RsHighlightUsagesTestBase::new()
                .with_config(config)
                .named(name)
                .do_test(call.string(0)?, &usages)
        }
        ("RsHighlightAwaitHandlerFactoryTest", "doTest") => {
            let lines = call
                .positional()
                .iter()
                .skip(1)
                .map(|arg| match arg {
                    Arg::Literal { value } => value
                        .as_u64()
                        .map(|line| line as usize)
                        .ok_or_else(|| Unsupported::new(format!("bad line number {value}"))),
                    other => Err(Unsupported::new(format!("bad line number {other:?}"))),
                })
                .collect::<Result<Vec<_>, _>>()?;
            RsHighlightUsagesTestBase::new()
                .with_config(config)
                .named(name)
                .do_await_test(call.string(0)?, &lines)
        }
        ("RsFoldingBuilderTest", "doTest") if call.positional().is_empty() => {
            RsFoldingTestBase::new()
                .with_config(config)
                .named(name)
                .do_test(name)
        }
        (class, callee) => {
            return Err(Unsupported::new(format!(
                "no presentation driver for `{class}.{callee}`"
            )));
        }
    }
    Ok(())
}

/// The `doTest(text)` helpers of the code vision tests:
/// `testProviders(text.trimIndent(), "main.rs", <the provider's group>)`,
/// `RsReferenceCodeVisionTest` with the `org.rust.code.vision.usage.slow` registry key set.
fn code_vision_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (group_id, slow_usages) = match ctx.file.class.as_str() {
        "RsImplementationsCodeVisionTest" => ("rust.inheritors", false),
        "RsReferenceCodeVisionTest" => ("rust.references", true),
        "RsVcsCodeVisionTestCase" => (crate::harness::VCS_CODE_VISION_PROVIDER_ID, false),
        other => {
            return Err(Unsupported::new(format!(
                "no code vision driver for `{other}`"
            )));
        }
    };
    CodeVisionTestCase::new()
        .with_config(ctx.config.clone())
        .test_wrapping(TestWrapping::None)
        .named(&ctx.method.name)
        .slow_usages(slow_usages)
        .test_providers(&trim_indent(ctx.call.string(0)?), "main.rs", &[group_id]);
    Ok(())
}

/// `RsTodoTest.doTest(text)`: `testTodos(text)` of a `.rs` file.
fn todo_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    TodoItemsTestCase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .test_todos(ctx.call.string(0)?, "rs");
    Ok(())
}

/// `RsParameterInfoHandlerTestBase.checkByText` in its `(code, hint, index)` and
/// `(code, *hintWithIndex)` forms, and `RsGenericParameterInfoHandlerTest.checkByText(code,
/// hint, where, index)`.
fn parameter_info_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let handler = ctx
        .file
        .base_class_args
        .iter()
        .find_map(|arg| match arg {
            Arg::Call { callee, .. } => ParameterInfoHandlerKind::from_class(callee),
            _ => None,
        })
        .ok_or_else(|| {
            Unsupported::new(format!(
                "no parameter info handler in {:?}",
                ctx.file.base_class_args
            ))
        })?;
    let index = |arg: &Arg| match arg {
        Arg::Literal { value } => value
            .as_i64()
            .ok_or_else(|| Unsupported::new(format!("bad parameter index {value}"))),
        other => Err(Unsupported::new(format!("bad parameter index {other:?}"))),
    };
    let code = call.string(0)?;
    let args = call.positional();
    let hints: Vec<(&str, i64)> =
        if call.defined_in.as_deref() == Some("RsGenericParameterInfoHandlerTest") {
            let hint = call.string(1)?;
            let where_ = call.string(2)?;
            let index = index(
                args.get(3)
                    .ok_or_else(|| Unsupported::new("`checkByText` without an index"))?,
            )?;
            if where_.is_empty() {
                vec![(hint, index)]
            } else {
                vec![(hint, index), (where_, 0)]
            }
        } else if let [_, Arg::String { value }, last] = args.as_slice() {
            vec![(value.as_str(), index(last)?)]
        } else {
            args[1..]
                .iter()
                .map(|arg| match arg {
                    Arg::Pair { first, second } => Ok((
                        first
                            .as_str()
                            .ok_or_else(|| Unsupported::new(format!("bad hint {first:?}")))?,
                        index(second)?,
                    )),
                    other => Err(Unsupported::new(format!("bad hint {other:?}"))),
                })
                .collect::<Result<_, _>>()?
        };
    RsParameterInfoHandlerTestBase::new(handler)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check_by_text(code, &hints);
    Ok(())
}

fn macro_expansion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let hooks = ctx.config.hooks.clone().unwrap_or_else(engine_hooks);
    let testmark = |arg: &Arg| match arg {
        Arg::Literal { value } if value.is_null() => Ok(None),
        Arg::Symbol { name } => hooks
            .testmark(name)
            .map(Some)
            .ok_or_else(|| Unsupported::new(format!("testmark `{name}` is not registered"))),
        other => Err(Unsupported::new(format!("bad testmark {other:?}"))),
    };
    match call.callee.as_str() {
        "doTest" => {
            let code = call.string(0)?;
            let positional = call.positional();
            let expected = positional[1..]
                .iter()
                .map(|arg| match arg {
                    Arg::String { value } => Ok((value.as_str(), None)),
                    Arg::Pair { first, second } => {
                        let expansion = first
                            .as_str()
                            .ok_or_else(|| Unsupported::new("expected expansion is not literal"))?;
                        Ok((expansion, testmark(second)?))
                    }
                    other => Err(Unsupported::new(format!(
                        "expected expansion is not literal: {other:?}"
                    ))),
                })
                .collect::<Result<Vec<_>, _>>()?;
            RsMacroExpansionTestBase::new()
                .with_config(ctx.config.clone())
                .named(&ctx.method.name)
                .do_test(code, &expected);
        }
        "checkSingleMacro" => RsMacroExpansionTestBase::new()
            .with_config(ctx.config.clone())
            .named(&ctx.method.name)
            .check_single_macro(call.string(0)?, call.string(1)?),
        "checkSingleMacroByTree" => RsMacroExpansionTestBase::new()
            .with_config(ctx.config.clone())
            .named(&ctx.method.name)
            .check_single_macro_by_tree(call.string(0)?, call.string(1)?),
        "doErrorTest" => RsMacroExpansionTestBase::new()
            .with_config(ctx.config.clone())
            .named(&ctx.method.name)
            .do_error_test(call.string(0)?),
        other => {
            return Err(Unsupported::new(format!(
                "no macro expansion driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// The escapable literal kind named `name`, e.g. `BYTE_STRING_LITERAL`.
fn escapable_literal_kind(name: &str) -> Option<SyntaxKind> {
    ESCAPABLE_LITERALS_TOKEN_SET
        .iter()
        .filter_map(SyntaxKind::from_raw)
        .find(|kind| kind.debug_name() == name)
}

fn golden_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let name = ctx.method.name.as_str();
    let class_is = |class: &str| ctx.file.class_chain().any(|it| it == class);
    if class_is("RsParsingTestCaseBase") {
        let data_path = ctx
            .file
            .base_class_strings()
            .first()
            .copied()
            .ok_or_else(|| {
                Unsupported::new("parser fixture directory is not a constructor argument")
            })?;
        let base = RsParsingTestBase::new(data_path);
        if ctx.call.callee == "checkFileParsed" {
            base.check_file_parsed(name);
            return Ok(());
        }
        let check_result = ctx
            .call
            .positional()
            .first()
            .and_then(|it| it.as_bool())
            .unwrap_or(true);
        if check_result {
            let has_errors = base.do_test(name);
            match data_path {
                "complete" if ctx.file.class == "RsCompleteParsingTestCase" => {
                    assert!(!has_errors, "unexpected parse errors in {name}")
                }
                "partial" => assert!(has_errors, "expected parse errors in {name}"),
                _ => {}
            }
        } else {
            base.check_file_parsed(name);
        }
        return Ok(());
    }
    if ctx.file.class == "RsLexingTestCase" {
        RsLexerTestBase::default().do_test(name);
        return Ok(());
    }
    if ctx.file.class == "RsHighlightingLexingTestCase" {
        RsLexerTestBase::new(dirs::LEXER_HIGHLIGHTING).do_highlighting_test(name);
        return Ok(());
    }
    if ctx.file.class == "RsEscapesLexerTestCase" {
        let lexer = match ctx.call.positional().first() {
            None => RsEscapesLexer::of(SyntaxKind::STRING_LITERAL),
            Some(Arg::Call { callee, args }) if callee == "RsEscapesLexer.of" => args
                .first()
                .and_then(Arg::symbol_name)
                .and_then(escapable_literal_kind)
                .and_then(RsEscapesLexer::of),
            Some(_) => None,
        }
        .ok_or_else(|| Unsupported::new("unsupported escapes lexer argument"))?;
        RsLexerTestBase::new(dirs::LEXER_ESCAPES).do_escapes_test(name, lexer);
        return Ok(());
    }
    if ctx.file.class == "MirBuildTest" {
        MirBuildTestBase::new()
            .with_config(ctx.config.clone())
            .named(name)
            .do_test(name);
        return Ok(());
    }
    Err(Unsupported::new(format!(
        "no golden driver for `{}.{}`",
        ctx.file.class, ctx.call.callee
    )))
}

fn test_proc_macro_attribute(arg: &Arg) -> Result<TestProcMacroAttribute, Unsupported> {
    match arg {
        Arg::Call { callee, args } if callee == "Attr" => match args.as_slice() {
            [Arg::String { value }, Arg::Literal { value: index }] => index
                .as_u64()
                .and_then(|it| usize::try_from(it).ok())
                .map(|index| TestProcMacroAttribute::Attr {
                    attr: value.clone(),
                    index,
                }),
            _ => None,
        },
        _ => match arg.symbol_name() {
            Some("None") => Some(TestProcMacroAttribute::None),
            Some("Derive") => Some(TestProcMacroAttribute::Derive),
            _ => None,
        },
    }
    .ok_or_else(|| Unsupported::new(format!("unknown proc macro attribute {arg:?}")))
}

fn proc_macro_attribute_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = ProcMacroAttributeTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    match call.callee.as_str() {
        "doTest" => {
            let expected = call
                .positional()
                .get(1)
                .ok_or_else(|| Unsupported::new("`doTest` without an expected attribute"))
                .and_then(|it| test_proc_macro_attribute(it))?;
            base.do_test(call.string(0)?, &expected);
        }
        "checkNotAProcMacroOwner" => base.check_not_a_proc_macro_owner(call.string(0)?),
        other => {
            return Err(Unsupported::new(format!(
                "no proc macro attribute driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `expect<T> { ... }`: the calls of the lambda, all with drivers, fail.
fn expect_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let exception = ctx
        .call
        .type_args
        .first()
        .map_or("Throwable", |it| it.rsplit('.').next().unwrap_or(it));
    let body = crate::kotlin_dsl::parse_lambda(ctx.call.code(0)?)?;
    let mut calls = Vec::with_capacity(body.len());
    for chain in &body {
        let [call] = chain.as_slice() else {
            return Err(Unsupported::new(format!(
                "unsupported statement in `expect`: {chain:?}"
            )));
        };
        let call = call.to_call()?;
        let driver = ctx
            .runner
            .find_driver(ctx.file, &call, true)
            .ok_or_else(|| {
                Unsupported::new(format!(
                    "no driver for `{}.{}`",
                    ctx.file.class, call.callee
                ))
            })?;
        calls.push((call, driver));
    }
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        for (call, driver) in &calls {
            driver(&DriverContext {
                runner: ctx.runner,
                file: ctx.file,
                method: ctx.method,
                call,
                config: ctx.config.clone(),
            })?;
        }
        Ok(())
    }));
    match result {
        Ok(Ok(())) => panic!("Expected exception `{exception}`"),
        Ok(Err(reason)) => Err(reason),
        Err(payload) if payload.is::<HookError>() => panic::resume_unwind(payload),
        Err(_) => {
            take_recorded_panic();
            Ok(())
        }
    }
}

/// The outcome of one test method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    /// The descriptor or configuration cannot run here (no toolchain, wrapping skipped...).
    Skipped(String),
    /// The method is not fully literal and must be ported by hand.
    NonLiteral,
    /// No driver, an unknown annotation argument, or an engine hook that is not wired.
    Unsupported(String),
    /// `@Ignore`d upstream.
    Ignored(String),
    /// An assertion of the test failed.
    Failed(String),
    /// The engine panicked.
    Panicked(String),
}

/// The outcome of one test method with its identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodResult {
    pub file: String,
    pub method: String,
    pub outcome: Outcome,
}

/// The outcomes of a corpus run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CorpusReport {
    pub results: Vec<MethodResult>,
}

impl CorpusReport {
    pub fn count(&self, predicate: impl Fn(&Outcome) -> bool) -> usize {
        self.results
            .iter()
            .filter(|it| predicate(&it.outcome))
            .count()
    }

    pub fn failures(&self) -> impl Iterator<Item = &MethodResult> {
        self.results
            .iter()
            .filter(|it| matches!(it.outcome, Outcome::Failed(_) | Outcome::Panicked(_)))
    }

    pub fn summary(&self) -> String {
        format!(
            "{} passed, {} failed, {} skipped, {} unsupported, {} non-literal",
            self.count(|it| *it == Outcome::Passed),
            self.count(|it| matches!(it, Outcome::Failed(_) | Outcome::Panicked(_))),
            self.count(|it| matches!(it, Outcome::Skipped(_))),
            self.count(|it| matches!(it, Outcome::Unsupported(_))),
            self.count(|it| *it == Outcome::NonLiteral),
        )
    }
}

/// Runs corpus test methods through drivers keyed by `(class, callee)`, where the class is
/// the test class or one of its base classes.
pub struct CorpusRunner {
    drivers: FxHashMap<(SmolStr, SmolStr), Driver>,
    non_literal_drivers: FxHashMap<(SmolStr, SmolStr), Driver>,
    methods: FxHashMap<(SmolStr, SmolStr), MethodDriver>,
    dropped: FxHashMap<(SmolStr, SmolStr), SmolStr>,
    supported_deferred: Vec<SmolStr>,
    skip_reasons: FxHashMap<SmolStr, SkipTestReason>,
    timeouts: FxHashMap<SmolStr, Duration>,
    toolchain_dependent: FxHashMap<(SmolStr, SmolStr), ToolchainDependency>,
    hooks: Arc<dyn TestEngineHooks>,
}

/// The Rust release whose standard library or tools no longer produce what a test expects.
#[derive(Debug, Clone)]
struct ToolchainDependency {
    since: (u64, u64),
    change: SmolStr,
}

impl Default for CorpusRunner {
    fn default() -> CorpusRunner {
        CorpusRunner::new(engine_hooks())
    }
}

impl CorpusRunner {
    /// A runner with the drivers of the typed test bases.
    pub fn new(hooks: Arc<dyn TestEngineHooks>) -> CorpusRunner {
        let mut runner = CorpusRunner {
            drivers: FxHashMap::default(),
            non_literal_drivers: FxHashMap::default(),
            methods: FxHashMap::default(),
            dropped: FxHashMap::default(),
            supported_deferred: Vec::new(),
            skip_reasons: FxHashMap::default(),
            timeouts: FxHashMap::default(),
            toolchain_dependent: FxHashMap::default(),
            hooks,
        };
        for callee in [
            "checkByText",
            "checkErrors",
            "checkWarnings",
            "checkInfo",
            "checkHighlighting",
            "checkByFileTree",
            "checkFixByText",
            "checkFixByTextWithoutHighlighting",
            "checkFixByFileTree",
            "checkFixByFileTreeWithoutHighlighting",
            "checkFixIsUnavailable",
            "checkFixIsUnavailableByFileTree",
            "checkFixAvailableInSelectionOnly",
            "checkDontTouchAstInOtherFiles",
            "checkFixByTextWithLiveTemplate",
        ] {
            runner.register("RsAnnotationTestBase", callee, annotation_driver);
        }
        for callee in ["checkFixByText", "checkFixIsUnavailable"] {
            runner.register("RemoveDbgFixesTest", callee, remove_dbg_fixes_driver);
        }
        for callee in ["doTest", "doTestNotChanged"] {
            runner.register("RsReferenceImporterTest", callee, reference_importer_driver);
        }
        runner.register("RsSSRTestBase", "doTest", ssr_driver);
        runner.register("DoctestFixTest", "doTest", doctest_fix_driver);
        runner.register(
            "RsDocHighlightingAnnotatorTest",
            "checkHighlightingStrict",
            highlighting_strict_driver,
        );
        runner.register(
            "RsNeedlessLifetimesInspectionTest",
            "doTest",
            needless_lifetimes_driver,
        );
        runner.register(
            "RsWhileTrueLoopInspectionTest",
            "checkFix",
            while_true_loop_fix_driver,
        );
        runner.register(
            "RsDuplicatedTraitMethodBindingInspectionTest",
            "doTest",
            weak_warnings_driver,
        );
        for callee in ["checkByText", "checkByFileTree"] {
            runner.register(
                "RsUnresolvedReferenceInspectionTest",
                callee,
                unresolved_reference_driver,
            );
        }
        for callee in [
            "checkAutoImportFixByText",
            "checkAutoImportFixIsUnavailable",
            "checkAutoImportFixByFileTree",
            "checkAutoImportFixByFileTreeWithoutHighlighting",
            "checkAutoImportFixIsUnavailableByFileTree",
            "checkAutoImportFixByTextWithoutHighlighting",
            "checkAutoImportFixByTextWithMultipleChoice",
            "checkAutoImportFixByFileTreeWithMultipleChoice",
            "checkAutoImportVariantsByText",
        ] {
            runner.register("AutoImportFixTestBase", callee, auto_import_driver);
        }
        runner.register("RsResolveTestBase", "checkByCode", resolve_driver);
        runner.register("RsResolveTestBase", "stubOnlyResolve", resolve_driver);
        runner.register("RsResolveTestBase", "checkByCodeGeneric", resolve_driver);
        runner.register("RsIncludeMacroResolveTest", "checkResolve", resolve_driver);
        runner.register(
            "RsStdlibResolveTest",
            "resolveDeriveTraits",
            resolve_derive_traits_driver,
        );
        runner.register(
            "RsFilePathResolveTest",
            "checkResolve",
            file_path_resolve_driver,
        );
        runner.register("RsMultiResolveTest", "doTest", multi_resolve_driver);
        runner.register("RsTypificationTestBase", "testExpr", typification_driver);
        runner.register(
            "RsTypificationTestBase",
            "stubOnlyTypeInfer",
            typification_driver,
        );
        runner.register("RsTypeResolvingTest", "testType", type_resolving_driver);
        runner.register(
            "RsIndexTypeInferenceTest",
            "doTest",
            index_type_inference_driver,
        );
        runner.register(
            "RsShortTypeRenderingTest",
            "testShortTypeExpr",
            short_type_rendering_driver,
        );
        for callee in ["doCopyPasteTest", "doCopyPasteTestWithLiveTemplate"] {
            runner.register(
                "RsConvertJsonToStructCopyPasteTest",
                callee,
                copy_paste_driver,
            );
        }
        runner.register(
            "RsConvertJsonToStructCopyPasteToolchainTest",
            "doCopyPasteTest",
            crate::toolchain::convert_json_to_struct_copy_paste_driver,
        );
        runner.register(
            "RsAddImportOnCopyPasteTest",
            "doCopyPasteTest",
            add_import_on_copy_paste_driver,
        );
        runner.register("RsNeedsDropTest", "doTest", needs_drop_driver);
        runner.register("RsRainbowVisitorTest", "checkRainbow", rainbow_driver);
        runner.register(
            "RsTyTraitObjectRegionTest",
            "doTest",
            ty_trait_object_region_driver,
        );
        runner.register(
            "RsCompletionSortingTest",
            "doTest",
            completion_sorting_driver,
        );
        runner.register("RsAdjustmentTest", "testExpr", adjustment_driver);
        runner.register("RsAdjustmentTest", "testFieldShorthand", adjustment_driver);
        runner.register(
            "RsMemoryCategorizationTest",
            "testExpr",
            memory_categorization_driver,
        );
        runner.register("RsLivenessTest", "check", liveness_driver);
        runner.register(
            "RsControlFlowGraphTest",
            "testCFG",
            control_flow_graph_driver,
        );
        runner.register(
            "RsMacroGraphBuilderTest",
            "check",
            macro_graph_builder_driver,
        );
        runner.register("RsMacroGraphWalkerTest", "check", macro_graph_walker_driver);
        for callee in [
            "doAvailableTest",
            "doAvailableSymmetricTest",
            "doAvailableTestWithLiveTemplate",
            "doUnavailableTest",
            "doAvailableTestWithFileTreeComplete",
            "checkAvailableInSelectionOnly",
        ] {
            runner.register("RsIntentionTestBase", callee, intention_driver);
        }
        runner.register(
            "AddFmtStringArgumentIntentionTest",
            "doTest",
            intention_driver,
        );
        runner.register("ToggleFeatureIntentionTest", "doTest", intention_driver);
        runner.register(
            "AddImportForPatternIntentionTest",
            "checkAutoImportVariantsByText",
            intention_driver,
        );
        for callee in [
            "doSingleCompletion",
            "doSingleCompletionByFileTree",
            "doFirstCompletion",
            "checkNoCompletion",
            "checkNoCompletionByFileTree",
            "checkContainsCompletion",
            "checkContainsCompletionByFileTree",
            "checkNotContainsCompletion",
            "checkCompletion",
            "checkSingleCompletion",
            "checkContainsCompletionPrefixes",
            "doSingleCompletionWithLiveTemplate",
            "checkCompletionWithLiveTemplate",
        ] {
            runner.register("RsCompletionTestBase", callee, completion_driver);
        }
        for callee in ["checkContains", "checkNotContains"] {
            runner.register(
                "RsFragmentSpecifierCompletionTest",
                callee,
                fragment_specifier_completion_driver,
            );
        }
        runner.register(
            "RsImplForCompletionTest",
            "checkCompletionInDumbModeOnly",
            completion_in_dumb_mode_only_driver,
        );
        runner.register(
            "RsPrimitiveTypeCompletionTest",
            "doTest",
            primitive_type_completion_driver,
        );
        for callee in ["doTest", "doTestWithTemplate"] {
            runner.register(
                "RsLambdaExprCompletionTest",
                callee,
                lambda_expr_completion_driver,
            );
        }
        for callee in [
            "doSingleAttributeCompletion",
            "checkAttributeCompletionByFileTree",
        ] {
            runner.register("RsAttributeCompletionTestBase", callee, completion_driver);
        }
        for callee in ["checkContainsCompletion", "checkSingleCompletion"] {
            runner.register(
                "RsConsoleCompletionTestBase",
                callee,
                console_completion_driver,
            );
        }
        runner.register(
            "RsConsoleFoldingTestBase",
            "doFoldingTest",
            console_folding_driver,
        );
        for callee in ["checkContainsCompletion", "checkNotContainsCompletion"] {
            runner.register(
                "RsCodeFragmentCompletionTestBase",
                callee,
                code_fragment_completion_driver,
            );
        }
        runner.register("RsInlineTestBase", "doTest", editing_driver);
        runner.register("RsInlineTestBase", "doUnavailableTest", editing_driver);
        runner.register("RsInlineTestBase", "expectError", editing_driver);
        for callee in ["doTest", "doTestByFileTree", "doTestWithConflicts"] {
            runner.register("RenameTest", callee, rename_driver);
        }
        runner.register("RsInlineValueTest", "doTest", editing_driver);
        runner.register("RsInlineValueTest", "checkError", editing_driver);
        for callee in [
            "doTest",
            "doTestCreateFile",
            "doTestConflictsError",
            "doTestNoConflicts",
        ] {
            runner.register("RsMoveTopLevelItemsTestBase", callee, editing_driver);
        }
        runner.register("RsExtractFunctionTest", "doTest", editing_driver);
        runner.register("ImplementMembersHandlerTest", "doTest", editing_driver);
        runner.register("RsGenerateBaseTest", "doTest", editing_driver);
        runner.register("RsGenerateBaseTest", "doUnavailableTest", editing_driver);
        runner.register("RsJoinLinesHandlerTestBase", "doTest", editing_driver);
        runner.register("RsJoinLinesHandlerTestBase", "doTestRaw", editing_driver);
        runner.register("RsSurrounderTestBase", "doTest", editing_driver);
        runner.register(
            "RsSurrounderTestBase",
            "doTestNotApplicable",
            editing_driver,
        );
        for callee in ["doTest", "doTestWithLiveTemplate", "doTestNotApplicable"] {
            runner.register("RsPostfixTemplateTest", callee, postfix_template_driver);
        }
        runner.register("RsSmartEnterProcessorTest", "doTest", editing_driver);
        runner.register("RsTypingTestBase", "doTestByText", editing_driver);
        runner.register("RsTypingTestBase", "doTest", editing_driver);
        runner.register("RsRawLiteralHashesBalancerTest", "doTest", editing_driver);
        runner.register(
            "RsAngleBraceTypedHandlerTest",
            "doComplexTest",
            editing_driver,
        );
        runner.register(
            "RsAttributeParenthesisTypedHandlerTest",
            "doComplexTest",
            editing_driver,
        );
        runner.register(
            "RsEnterInStringLiteralHandlerTest",
            "doTest",
            editing_driver,
        );
        runner.register(
            "RsEnterInLineCommentHandlerTest",
            "doDoctestTestByText",
            editing_driver,
        );
        runner.register("RsBraceMatcherTest", "doTest", editing_driver);
        runner.register("RsBraceMatcherTest", "doMatch", editing_driver);
        runner.register("RsBraceMatcherTest", "noMatch", editing_driver);
        runner.register(
            "RsLineMarkerProviderTestBase",
            "doTestByText",
            editing_driver,
        );
        runner.register(
            "RsImplsLineMarkerProviderTest",
            "doPopupTest",
            impls_line_marker_popup_driver,
        );
        runner.register(
            "CargoExecutableRunLineMarkerContributorTest",
            "doTest",
            editing_driver,
        );
        runner.register(
            "CargoFeatureLineMarkerProviderTest",
            "doTest",
            editing_driver,
        );
        runner.register(
            "RsMethodLineSeparatorProviderTest",
            "doTest",
            editing_driver,
        );
        for callee in ["doTest", "doCustomUrlTest"] {
            runner.register(
                "CargoCrateDocLineMarkerProviderTest",
                callee,
                cargo_crate_doc_line_marker_driver,
            );
        }
        runner.register(
            "CargoTomlLineMarkerProviderTestBase",
            "doTestByText",
            editing_driver,
        );
        for callee in ["moveDown", "moveUp", "moveDownAndBackUp"] {
            runner.register("RsStatementUpDownMoverTestBase", callee, editing_driver);
        }
        runner.register("RsItemUpDownMoverTest", "doTest", editing_driver);
        runner.register("RsFormatterTestBase", "doTextTest", editing_driver);
        runner.register("RsFormatterTestBase", "doTest", editing_driver);
        runner.register("RsFormatterTestBase", "checkNotChanged", editing_driver);
        runner.register("RsQuickDocumentationTest", "doTest", presentation_driver);
        runner.register(
            "RsQuickDocumentationTest",
            "doTestRegex",
            presentation_driver,
        );
        runner.register(
            "RsCodeHighlightingInQuickDocumentationTest",
            "doTest",
            presentation_driver,
        );
        runner.register("RsQuickNavigationInfoTest", "doTest", presentation_driver);
        runner.register("RsQuickDefinitionTest", "doTest", presentation_driver);
        runner.register("RsRenderedDocumentationTest", "doTest", presentation_driver);
        runner.register("RsResolveLinkTest", "doTest", presentation_driver);
        runner.register("RsStdlibResolveLinkTest", "doTest", presentation_driver);
        for callee in ["doUrlTestByText", "doUrlTestByFileTree"] {
            runner.register("RsDocumentationProviderTest", callee, presentation_driver);
        }
        runner.register(
            "RsExternalDocUrlTest",
            "doCustomUrlTestByFileTree",
            presentation_driver,
        );
        runner.register("RsFoldingBuilderTest", "doTest", presentation_driver);
        for class in [
            "RsHighlightExitPointsHandlerFactoryTest",
            "RsHighlightAwaitHandlerFactoryTest",
        ] {
            runner.register(class, "doTest", presentation_driver);
        }
        runner.register("RsInlayTypeHintsTestBase", "checkByText", editing_driver);
        runner.register(
            "RsChainMethodTypeHintsProviderTest",
            "doTest",
            editing_driver,
        );
        runner.register(
            "RsInlayParameterHintsProviderTest",
            "checkByText",
            editing_driver,
        );
        runner.register(
            "RsParameterInfoHandlerTestBase",
            "checkByText",
            parameter_info_driver,
        );
        for class in [
            "RsImplementationsCodeVisionTest",
            "RsReferenceCodeVisionTest",
            "RsVcsCodeVisionTestCase",
        ] {
            runner.register(class, "doTest", code_vision_driver);
        }
        runner.register("RsTodoTest", "doTest", todo_driver);
        for callee in [
            "doTest",
            "checkSingleMacro",
            "checkSingleMacroByTree",
            "doErrorTest",
        ] {
            runner.register("RsMacroExpansionTestBase", callee, macro_expansion_driver);
        }
        runner.register("RsParsingTestCaseBase", "doTest", golden_driver);
        runner.register("RsParsingTestCaseBase", "checkFileParsed", golden_driver);
        runner.register("RsLexingTestCase", "doTest", golden_driver);
        runner.register("RsHighlightingLexingTestCase", "doTest", golden_driver);
        runner.register("RsEscapesLexerTestCase", "doTest", golden_driver);
        runner.register("MirBuildTest", "doTest", golden_driver);
        for class in ["MaybeUninitializedPlacesTest", "BorrowsTest"] {
            runner.register(class, "doTest", mir_dataflow_driver);
        }
        runner.register(
            "ProcMacroAttributeTest",
            "doTest",
            proc_macro_attribute_driver,
        );
        runner.register(
            "ProcMacroAttributeTest",
            "checkNotAProcMacroOwner",
            proc_macro_attribute_driver,
        );
        runner.register_non_literal("*", "expect", expect_driver);
        runner.register_non_literal(
            "RsAnnotationTestBase",
            "checkByCodeFragment",
            annotation_driver,
        );
        runner.register_non_literal(
            "RsWithToolchainAnnotationTestBase",
            "check",
            crate::toolchain::toolchain_annotation_driver,
        );
        for callee in ["doUnavailableTest", "doTestRename", "doTestChangeSignature"] {
            runner.register_non_literal(
                "RsSuggestedRefactoringTestBase",
                callee,
                crate::suggested_refactoring::suggested_refactoring_driver,
            );
        }
        runner
    }

    /// Registers `driver` for calls of `callee` in tests extending (or being) `class`.
    pub fn register(&mut self, class: &str, callee: &str, driver: Driver) {
        self.drivers
            .insert((SmolStr::new(class), SmolStr::new(callee)), driver);
    }

    /// Registers the hand-ported test method `method` of `class` (or of classes extending it).
    /// Methods match by their Kotlin name, else by their [`ported_name`].
    #[track_caller]
    pub fn register_method(
        &mut self,
        class: &str,
        method: &str,
        driver: impl Fn(&MethodContext<'_>) -> Result<(), Unsupported> + Send + Sync + 'static,
    ) {
        let previous = self.methods.insert(
            (SmolStr::new(class), SmolStr::new(method)),
            Box::new(driver),
        );
        assert!(previous.is_none(), "`{class}.{method}` is ported twice");
    }

    /// Registers the hand port of the method of `class` whose Kotlin name or [`ported_name`]
    /// is `name`.
    #[track_caller]
    pub fn register_ported(&mut self, class: &str, name: &str, test: PortedTest) {
        self.register_method(class, name, move |ctx| {
            test(ctx);
            Ok(())
        });
    }

    /// Marks the method `method` of `class` as testing a part of the plugin that is dropped by
    /// design, like a Swing settings page; it is reported as ignored.
    #[track_caller]
    pub fn register_dropped(&mut self, class: &str, method: &str, reason: &str) {
        let previous = self.dropped.insert(
            (SmolStr::new(class), SmolStr::new(method)),
            SmolStr::new(reason),
        );
        assert!(previous.is_none(), "`{class}.{method}` is dropped twice");
    }

    /// The hand-ported and dropped methods as `(class, Kotlin or ported name)` pairs.
    pub fn ported_methods(&self) -> impl Iterator<Item = (&str, &str)> {
        self.methods
            .keys()
            .chain(self.dropped.keys())
            .map(|(class, name)| (class.as_str(), name.as_str()))
    }

    /// Registers `driver` for calls of `callee` in methods of `class` (or of classes extending
    /// it) that are not fully literal, for classes whose non-literal methods consist only of
    /// such calls, with `code` arguments the driver understands; drivers registered for the
    /// class `*` apply to every class.
    pub fn register_non_literal(&mut self, class: &str, callee: &str, driver: Driver) {
        self.non_literal_drivers
            .insert((SmolStr::new(class), SmolStr::new(callee)), driver);
    }

    /// Runs the tests of the Kotlin files below `prefix` although the plan defers them: the
    /// harness supports them now.
    pub fn support_deferred(&mut self, prefix: &str) {
        self.supported_deferred.push(SmolStr::new(prefix));
    }

    /// Skips the tests of `class` (or of classes extending it) for which `reason` gives a
    /// reason, like an override of `runTestRunnable` returning early.
    pub fn register_skip_reason(&mut self, class: &str, reason: SkipTestReason) {
        self.skip_reasons.insert(SmolStr::new(class), reason);
    }

    /// Gives the tests of `class` (or of classes extending it) `timeout` instead of the shorter
    /// default timeout of the corpus, for tests that take long by design, like the performance
    /// tests, which JUnit runs without a time limit.
    pub fn register_timeout(&mut self, class: &str, timeout: Duration) {
        self.timeouts.insert(SmolStr::new(class), timeout);
    }

    /// The timeout registered for the nearest class of `class_chain`, a class and its base
    /// classes.
    pub fn timeout<'a>(&self, class_chain: impl IntoIterator<Item = &'a str>) -> Option<Duration> {
        class_chain
            .into_iter()
            .find_map(|class| self.timeouts.get(class).copied())
    }

    /// Marks the method `method` of `class` as expecting the standard library or the tools of
    /// Rust releases before `since` (`major.minor`), which `change` changed. Like a
    /// `@MaxRustcVersion` annotation, the test is skipped when the toolchain of the machine is
    /// at least that new.
    #[track_caller]
    pub fn register_toolchain_dependent(
        &mut self,
        class: &str,
        method: &str,
        since: &str,
        change: &str,
    ) {
        let (major, minor) = since
            .split_once('.')
            .and_then(|(major, minor)| Some((major.parse().ok()?, minor.parse().ok()?)))
            .unwrap_or_else(|| panic!("`{since}` is not a `major.minor` Rust release"));
        let previous = self.toolchain_dependent.insert(
            (SmolStr::new(class), SmolStr::new(method)),
            ToolchainDependency {
                since: (major, minor),
                change: SmolStr::new(change),
            },
        );
        assert!(
            previous.is_none(),
            "`{class}.{method}` is registered as toolchain dependent twice"
        );
    }

    /// Why the method cannot run with the toolchain of the machine, see
    /// [`CorpusRunner::register_toolchain_dependent`].
    fn toolchain_skip_reason(&self, file: &CorpusFile, method: &TestMethod) -> Option<String> {
        let dependency = file.class_chain().find_map(|class| {
            self.toolchain_dependent
                .get(&(SmolStr::new(class), SmolStr::new(&method.name)))
        })?;
        let version = &test_toolchain()?
            .rustc_info
            .as_ref()?
            .version
            .as_ref()?
            .semver;
        let (major, minor) = dependency.since;
        ((version.major, version.minor) >= dependency.since).then(|| {
            format!(
                "Rust {major}.{minor} changed {}; the test expects an older release, {version} found",
                dependency.change
            )
        })
    }

    /// Whether the tests of the Kotlin file `kotlin` run although the plan defers them.
    pub fn supports_deferred(&self, kotlin: &str) -> bool {
        self.supported_deferred
            .iter()
            .any(|prefix| kotlin.starts_with(prefix.as_str()))
    }

    fn method_driver(&self, file: &CorpusFile, method: &TestMethod) -> Option<&MethodDriver> {
        file.class_chain().find_map(|class| {
            let class = SmolStr::new(class);
            self.methods
                .get(&(class.clone(), SmolStr::new(&method.name)))
                .or_else(|| {
                    self.methods
                        .get(&(class, SmolStr::new(ported_name(&method.name))))
                })
        })
    }

    fn driver(&self, file: &CorpusFile, method: &TestMethod, call: &Call) -> Option<Driver> {
        self.find_driver(file, call, method.fully_literal)
    }

    /// The driver of `call` in `file`, for literal calls or for calls of methods that are not
    /// fully literal.
    pub fn find_driver(&self, file: &CorpusFile, call: &Call, literal: bool) -> Option<Driver> {
        let (drivers, any_class) = if literal {
            (&self.drivers, None)
        } else {
            (&self.non_literal_drivers, Some("*"))
        };
        file.class_chain()
            .chain(call.defined_in.as_deref())
            .chain(any_class)
            .find_map(|class| {
                drivers
                    .get(&(SmolStr::new(class), SmolStr::new(&call.callee)))
                    .copied()
            })
    }

    /// Whether the method can run here: it is fully literal, ported by hand, or consists of
    /// calls with drivers for methods that are not fully literal.
    pub fn handles(&self, file: &CorpusFile, method: &TestMethod) -> bool {
        method.fully_literal
            || self.method_driver(file, method).is_some()
            || (!method.calls.is_empty()
                && method
                    .calls
                    .iter()
                    .all(|call| self.driver(file, method, call).is_some()))
    }

    /// Runs one test method.
    pub fn run_method(&self, file: &CorpusFile, method: &TestMethod) -> Outcome {
        let ignored = file
            .class_annotations
            .iter()
            .chain(&method.annotations)
            .any(|it| it.name == "Ignore");
        if ignored {
            return Outcome::Ignored("ignored upstream".to_owned());
        }
        if let Some(reason) = self
            .dropped
            .get(&(SmolStr::new(&file.class), SmolStr::new(&method.name)))
        {
            return Outcome::Ignored(format!("dropped by design: {reason}"));
        }
        if !self.handles(file, method) {
            return Outcome::NonLiteral;
        }
        let method_driver = self.method_driver(file, method);
        let (mut config, expectation) = match test_config(file, method, &*self.hooks) {
            Ok(it) => it,
            Err(reason) => return Outcome::Unsupported(reason.0),
        };
        config.hooks = Some(self.hooks.clone());
        if file.class_chain().any(|it| it == "RsWithToolchainTestBase") {
            let base = RsWithToolchainTestBase::new(
                RsTestBase::new()
                    .named(&method.name)
                    .with_config(config.clone()),
            );
            if let Some(reason) = base.skip_test_reason() {
                return Outcome::Skipped(reason);
            }
        } else {
            let probe = RsTestBase::new().with_config(config.clone());
            if let Some(reason) = probe.skip_test_reason() {
                return Outcome::Skipped(reason);
            }
        }
        if let Some(reason) = self.toolchain_skip_reason(file, method) {
            return Outcome::Skipped(reason);
        }
        let base = RsTestBase::new()
            .named(&method.name)
            .with_config(config.clone());
        let class_skip_reason = file
            .class_chain()
            .filter_map(|class| self.skip_reasons.get(class))
            .find_map(|reason| reason(&base));
        if let Some(reason) = class_skip_reason {
            return Outcome::Skipped(reason);
        }
        let mut drivers = Vec::with_capacity(method.calls.len());
        if method_driver.is_none() {
            for call in &method.calls {
                match self.driver(file, method, call) {
                    Some(driver) => drivers.push((call, driver)),
                    None => {
                        return Outcome::Unsupported(format!(
                            "no driver for `{}.{}`",
                            file.class, call.callee
                        ));
                    }
                }
            }
        }
        take_recorded_panic();
        let result = panic::catch_unwind(AssertUnwindSafe(|| {
            if let Some(method_driver) = method_driver {
                return method_driver(&MethodContext {
                    runner: self,
                    file,
                    method,
                    config: config.clone(),
                });
            }
            for (call, driver) in &drivers {
                let ctx = DriverContext {
                    runner: self,
                    file,
                    method,
                    call,
                    config: config.clone(),
                };
                driver(&ctx)?;
            }
            Ok::<(), Unsupported>(())
        }));
        match (result, expectation) {
            (Ok(Err(reason)), _) => Outcome::Unsupported(reason.0),
            (Ok(Ok(())), Expectation::Success) => Outcome::Passed,
            (Ok(Ok(())), Expectation::Failure) => {
                Outcome::Failed("expected the test to fail".to_owned())
            }
            (Err(payload), expectation) => match payload.downcast::<HookError>() {
                Ok(error) => Outcome::Unsupported(error.to_string()),
                Err(_) if expectation == Expectation::Failure => Outcome::Passed,
                Err(payload) => {
                    let message = panic_message(payload.as_ref());
                    match take_recorded_panic() {
                        Some(recorded) if !recorded.is_test_failure() => {
                            Outcome::Panicked(format!(
                                "panicked at {}:{}:{}: {message}",
                                recorded.file, recorded.line, recorded.column
                            ))
                        }
                        _ => Outcome::Failed(message),
                    }
                }
            },
        }
    }

    /// Runs all methods of a corpus file.
    pub fn run_file(&self, file: &CorpusFile) -> CorpusReport {
        CorpusReport {
            results: file
                .methods
                .iter()
                .map(|method| MethodResult {
                    file: file.file.clone(),
                    method: method.name.clone(),
                    outcome: self.run_method(file, method),
                })
                .collect(),
        }
    }
}

/// The golden directory of a parser test class, for tooling that lists fixtures.
pub fn parser_fixtures(file: &CorpusFile) -> Option<GoldenDir> {
    let data_path = file.base_class_strings().first().copied()?;
    Some(GoldenDir::new(&format!(
        "org/rust/lang/core/parser/fixtures/{data_path}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::UnwiredEngine;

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
}
