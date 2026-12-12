//! The JSON schema of the extracted corpus and the lookup of corpus files and test classes.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;
use serde::Deserialize;

use crate::golden::GoldenDir;
use crate::json_runner::Unsupported;
use crate::util::intellij_testdata_dir;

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

/// The golden directory of a parser test class, for tooling that lists fixtures.
pub fn parser_fixtures(file: &CorpusFile) -> Option<GoldenDir> {
    let data_path = file.base_class_strings().first().copied()?;
    Some(GoldenDir::new(&format!(
        "org/rust/lang/core/parser/fixtures/{data_path}"
    )))
}
