use rover_base::ids::FileId;

use super::*;
use crate::ast_traits::AstToken;
use crate::red::SyntaxToken;

fn parse(text: &str) -> TomlFile {
    let file = parse_toml_file(text, FileId(0));
    assert_eq!(file.syntax().text(), text, "the tree must be lossless");
    file
}

fn parse_valid(text: &str) -> TomlFile {
    let file = parse(text);
    assert_eq!(file.syntax_errors(), [], "unexpected errors in:\n{text}");
    file
}

fn dump(text: &str) -> String {
    parse(text).syntax().debug_dump(&toml_kind_name)
}

fn errors(text: &str) -> Vec<(String, String)> {
    parse(text)
        .syntax_errors()
        .into_iter()
        .map(|error| (error.message.to_string(), text[error.range].to_owned()))
        .collect()
}

fn header_names(file: &TomlFile) -> Vec<String> {
    file.syntax()
        .children()
        .filter_map(AnyTomlHeaderOwner::cast)
        .map(|table| key_name(&table.header().unwrap().key().unwrap()))
        .collect()
}

fn key_name(key: &TomlKey) -> String {
    key.segments()
        .map(|segment| segment.name().unwrap())
        .collect::<Vec<_>>()
        .join(".")
}

fn entry_names(owner: &impl TomlKeyValueOwner) -> Vec<String> {
    owner
        .entries()
        .map(|entry| key_name(&entry.key().unwrap()))
        .collect()
}

fn table(file: &TomlFile, name: &str) -> TomlTable {
    file.tables()
        .find(|table| key_name(&table.header().unwrap().key().unwrap()) == name)
        .unwrap_or_else(|| panic!("no table `{name}`"))
}

fn entry(owner: &impl TomlKeyValueOwner, name: &str) -> TomlValue {
    owner
        .entries()
        .find(|entry| key_name(&entry.key().unwrap()) == name)
        .and_then(|entry| entry.value())
        .unwrap_or_else(|| panic!("no entry `{name}`"))
}

fn string_value(value: &TomlValue) -> Option<String> {
    match value {
        TomlValue::Literal(literal) => match literal.kind()? {
            TomlLiteralKind::String(string) => string.value(),
            _ => None,
        },
        _ => None,
    }
}

fn string_array(value: &TomlValue) -> Vec<String> {
    let TomlValue::Array(array) = value else {
        panic!("not an array: {value:?}");
    };
    array
        .elements()
        .map(|element| string_value(&element).unwrap())
        .collect()
}

fn literal_kind(value: &str) -> TomlLiteralKind {
    TomlPsiFactory::create_literal(value)
        .and_then(|literal| literal.kind())
        .unwrap_or_else(|| panic!("`{value}` is not a literal"))
}

fn string(value: &str) -> Option<String> {
    match literal_kind(value) {
        TomlLiteralKind::String(string) => string.value(),
        kind => panic!("`{value}` is not a string: {kind:?}"),
    }
}

fn number(value: &str) -> TomlNumber {
    match literal_kind(value) {
        TomlLiteralKind::Number(number) => number,
        kind => panic!("`{value}` is not a number: {kind:?}"),
    }
}

const PACKAGE_MANIFEST: &str = r#"# A typical package manifest.
cargo-features = ["edition2024"]

[package]
name = "hello-world"
version = "0.1.0"
authors = [
    "Alice <alice@example.com>", # the author
    'Bob <bob@example.com>',
]
edition = "2021"
description = """
A package with a "multiline"
description."""
publish = false

[lib]
path = "src/lib.rs"
crate-type = ["cdylib", "rlib"]

[[bin]]
name = "hello"
path = "src/main.rs"

[[bin]]
name = "hello-cli"
required-features = ["cli"]

[features]
default = ["std"]
std = []
cli = ["dep:clap", "serde?/std"]

[dependencies]
serde = { version = "1.0.190", features = ["derive"], default-features = false }
clap = { version = "4", optional = true }
log = "0.4"
local = { path = "../local" }
renamed = { package = "original-name", git = "https://github.com/example/original", branch = "main" }

[dependencies.regex]
version = "1.10"
default-features = false
features = ["std", "unicode-perl"]

[dev-dependencies]
pretty_assertions = "1"

[build-dependencies]
cc = "1.0"

[target.'cfg(unix)'.dependencies]
libc = "0.2"

[target."cfg(windows)".dependencies]
winapi = { version = "0.3", features = ["winuser"] }

[target.x86_64-pc-windows-gnu.dev-dependencies]
windows-sys = "0.52"

[profile.release]
opt-level = 3
lto = "fat"
codegen-units = 1
debug = 1.5e0
strip = true

[profile.dev.package."*"]
opt-level = 2

[package.metadata.docs.rs]
all-features = true
rustdoc-args = ["--cfg", "docsrs"]
"#;

const WORKSPACE_MANIFEST: &str = r#"[workspace]
resolver = "2"
members = [
    "crates/*",
    "tools/xtask",
]
exclude = ["target", 'vendor']

[workspace.package]
version = "0.3.0"
edition = "2021"
license = "MIT OR Apache-2.0"
rust-version = "1.75"

[workspace.dependencies]
anyhow = "1.0.75"
serde = { version = "1.0", features = ["derive", "rc"] }
my-crate = { path = "crates/my-crate", version = "0.3.0" }
tokio.version = "1"
tokio.features = ["full"]

[workspace.lints.rust]
unsafe_code = "forbid"

[workspace.lints.clippy]
all = { level = "deny", priority = -1 }

[patch.crates-io]
serde = { git = "https://github.com/serde-rs/serde" }
"#;

#[test]
fn kinds_round_trip_through_raw() {
    for (index, kind) in TomlSyntaxKind::ALL.iter().enumerate() {
        assert_eq!(usize::from(kind.raw().raw()), index);
        assert_eq!(TomlSyntaxKind::from_raw(kind.raw()), Some(*kind));
    }
    let past_end = RawSyntaxKind::new(TomlSyntaxKind::ALL.len() as u16);
    assert_eq!(TomlSyntaxKind::from_raw(past_end), None);
    assert!(TomlSyntaxKind::COMMENT.is_trivia());
    assert!(!TomlSyntaxKind::BARE_KEY.is_trivia());
}

#[test]
fn tree_structure() {
    let text =
        "# leading\nname = \"foo\" # trailing\n\n[dependencies]\nserde = { version = \"1\" }\n";
    assert_eq!(
        dump(text),
        r##"TOML_FILE@0..76
  COMMENT@0..9 "# leading"
  NEWLINE@9..10 "\n"
  TOML_KEY_VALUE@10..22
    TOML_KEY@10..14
      TOML_KEY_SEGMENT@10..14
        BARE_KEY@10..14 "name"
    WHITESPACE@14..15 " "
    EQ@15..16 "="
    WHITESPACE@16..17 " "
    TOML_LITERAL@17..22
      BASIC_STRING@17..22 "\"foo\""
  WHITESPACE@22..23 " "
  COMMENT@23..33 "# trailing"
  NEWLINE@33..35 "\n\n"
  TOML_TABLE@35..75
    TOML_TABLE_HEADER@35..49
      L_BRACKET@35..36 "["
      TOML_KEY@36..48
        TOML_KEY_SEGMENT@36..48
          BARE_KEY@36..48 "dependencies"
      R_BRACKET@48..49 "]"
    NEWLINE@49..50 "\n"
    TOML_KEY_VALUE@50..75
      TOML_KEY@50..55
        TOML_KEY_SEGMENT@50..55
          BARE_KEY@50..55 "serde"
      WHITESPACE@55..56 " "
      EQ@56..57 "="
      WHITESPACE@57..58 " "
      TOML_INLINE_TABLE@58..75
        L_CURLY@58..59 "{"
        WHITESPACE@59..60 " "
        TOML_KEY_VALUE@60..73
          TOML_KEY@60..67
            TOML_KEY_SEGMENT@60..67
              BARE_KEY@60..67 "version"
          WHITESPACE@67..68 " "
          EQ@68..69 "="
          WHITESPACE@69..70 " "
          TOML_LITERAL@70..73
            BASIC_STRING@70..73 "\"1\""
        WHITESPACE@73..74 " "
        R_CURLY@74..75 "}"
  NEWLINE@75..76 "\n"
"##
    );
}

#[test]
fn package_manifest() {
    let file = parse_valid(PACKAGE_MANIFEST);
    assert_eq!(file.syntax().file_id(), Some(FileId(0)));
    assert_eq!(entry_names(&file.tables().next().unwrap()).len(), 6);
    assert_eq!(
        file.entries()
            .map(|entry| key_name(&entry.key().unwrap()))
            .collect::<Vec<_>>(),
        ["cargo-features"]
    );
    assert_eq!(
        header_names(&file),
        [
            "package",
            "lib",
            "bin",
            "bin",
            "features",
            "dependencies",
            "dependencies.regex",
            "dev-dependencies",
            "build-dependencies",
            "target.cfg(unix).dependencies",
            "target.cfg(windows).dependencies",
            "target.x86_64-pc-windows-gnu.dev-dependencies",
            "profile.release",
            "profile.dev.package.*",
            "package.metadata.docs.rs",
        ]
    );
    assert_eq!(file.array_tables().count(), 2);

    let package = table(&file, "package");
    assert_eq!(
        entry_names(&package),
        [
            "name",
            "version",
            "authors",
            "edition",
            "description",
            "publish"
        ]
    );
    assert_eq!(
        string_array(&entry(&package, "authors")),
        ["Alice <alice@example.com>", "Bob <bob@example.com>"]
    );
    assert_eq!(
        string_value(&entry(&package, "description")).unwrap(),
        "A package with a \"multiline\"\ndescription."
    );

    let bins: Vec<_> = file.array_tables().collect();
    assert_eq!(string_value(&entry(&bins[1], "name")).unwrap(), "hello-cli");

    let features = table(&file, "features");
    assert_eq!(entry_names(&features), ["default", "std", "cli"]);
    assert_eq!(string_array(&entry(&features, "std")), Vec::<String>::new());
    assert_eq!(
        string_array(&entry(&features, "cli")),
        ["dep:clap", "serde?/std"]
    );

    let dependencies = table(&file, "dependencies");
    assert_eq!(
        entry_names(&dependencies),
        ["serde", "clap", "log", "local", "renamed"]
    );
    let TomlValue::InlineTable(serde) = entry(&dependencies, "serde") else {
        panic!("serde must be an inline table");
    };
    assert_eq!(
        entry_names(&serde),
        ["version", "features", "default-features"]
    );
    assert_eq!(string_array(&entry(&serde, "features")), ["derive"]);
    let TomlValue::Literal(default_features) = entry(&serde, "default-features") else {
        panic!("default-features must be a literal");
    };
    let Some(TomlLiteralKind::Boolean(default_features)) = default_features.kind() else {
        panic!("default-features must be a boolean");
    };
    assert!(!default_features.value());
    assert_eq!(string_value(&entry(&dependencies, "log")).unwrap(), "0.4");

    let regex = table(&file, "dependencies.regex");
    assert_eq!(
        string_array(&entry(&regex, "features")),
        ["std", "unicode-perl"]
    );

    let unix = table(&file, "target.cfg(unix).dependencies");
    let segments: Vec<_> = unix.header().unwrap().key().unwrap().segments().collect();
    assert_eq!(segments[1].syntax().text(), "'cfg(unix)'");
    assert_eq!(segments[1].name().unwrap(), "cfg(unix)");

    let release = table(&file, "profile.release");
    let TomlValue::Literal(debug) = entry(&release, "debug") else {
        panic!("debug must be a literal");
    };
    let Some(TomlLiteralKind::Number(debug)) = debug.kind() else {
        panic!("debug must be a number");
    };
    assert_eq!(debug.as_f64(), Some(1.5));
}

#[test]
fn workspace_manifest() {
    let file = parse_valid(WORKSPACE_MANIFEST);
    let workspace = table(&file, "workspace");
    assert_eq!(entry_names(&workspace), ["resolver", "members", "exclude"]);
    assert_eq!(
        string_array(&entry(&workspace, "members")),
        ["crates/*", "tools/xtask"]
    );
    assert_eq!(
        string_array(&entry(&workspace, "exclude")),
        ["target", "vendor"]
    );

    let dependencies = table(&file, "workspace.dependencies");
    assert_eq!(
        entry_names(&dependencies),
        [
            "anyhow",
            "serde",
            "my-crate",
            "tokio.version",
            "tokio.features"
        ]
    );
    let dotted = dependencies.entries().nth(3).unwrap().key().unwrap();
    assert_eq!(dotted.segments().count(), 2);
    assert_eq!(dotted.syntax().text(), "tokio.version");

    let clippy = table(&file, "workspace.lints.clippy");
    let TomlValue::InlineTable(all) = entry(&clippy, "all") else {
        panic!("`all` must be an inline table");
    };
    let TomlValue::Literal(priority) = entry(&all, "priority") else {
        panic!("priority must be a literal");
    };
    let Some(TomlLiteralKind::Number(priority)) = priority.kind() else {
        panic!("priority must be a number");
    };
    assert_eq!(priority.as_i64(), Some(-1));
    assert_eq!(header_names(&file).last().unwrap(), "patch.crates-io");
}

#[test]
fn repository_manifests() {
    for manifest in [
        include_str!("../../../../../Cargo.toml"),
        include_str!("../../../../Cargo.toml"),
        include_str!("../../Cargo.toml"),
    ] {
        let file = parse_valid(manifest);
        assert!(file.tables().count() > 0);
    }
}

#[test]
fn navigation_matches_psi_shape() {
    let file = parse_valid("[dependencies]\nfoo = { version = \"1\", features = [\"a\"] }\n");
    let array = file
        .syntax()
        .descendants()
        .find_map(TomlArray::cast)
        .unwrap();
    let element = array.elements().next().unwrap();
    assert_eq!(element.syntax().parent().unwrap(), *array.syntax());

    // The containing dependency key of a feature value, as `Util.kt` computes it.
    let features = TomlKeyValue::cast(array.syntax().parent().unwrap()).unwrap();
    let owner = AnyTomlKeyValueOwner::cast(features.syntax().parent().unwrap()).unwrap();
    assert!(matches!(owner, AnyTomlKeyValueOwner::InlineTable(_)));
    let dependency = TomlKeyValue::cast(owner.syntax().parent().unwrap()).unwrap();
    assert_eq!(key_name(&dependency.key().unwrap()), "foo");

    let header_owner = element
        .syntax()
        .ancestors()
        .find_map(AnyTomlHeaderOwner::cast)
        .unwrap();
    assert_eq!(
        key_name(&header_owner.header().unwrap().key().unwrap()),
        "dependencies"
    );
    assert_eq!(element.containing_file(), Some(file));
}

#[test]
fn key_segments() {
    let file = parse_valid(
        "a.\"b.c\".'d' = 1\n\"\\u00e9t\\u00E9\" = 2\n1.2 = 3\ntrue = 4\n\"\" = 5\n a . b = 6\n",
    );
    let keys: Vec<Vec<Option<String>>> = file
        .entries()
        .map(|entry| {
            entry
                .key()
                .unwrap()
                .segments()
                .map(|segment| segment.name())
                .collect()
        })
        .collect();
    let some = |names: &[&str]| -> Vec<Option<String>> {
        names.iter().map(|name| Some(name.to_string())).collect()
    };
    assert_eq!(
        keys,
        [
            some(&["a", "b.c", "d"]),
            some(&["été"]),
            some(&["1", "2"]),
            some(&["true"]),
            some(&[""]),
            some(&["a", "b"]),
        ]
    );
    let invalid = parse("\"\\q\" = 1\n");
    let segment = invalid
        .syntax()
        .descendants()
        .find_map(TomlKeySegment::cast)
        .unwrap();
    assert_eq!(segment.name(), None);
}

#[test]
fn literal_kinds() {
    assert!(matches!(literal_kind("true"), TomlLiteralKind::Boolean(b) if b.value()));
    assert!(matches!(literal_kind("false"), TomlLiteralKind::Boolean(b) if !b.value()));
    for date_time in [
        "1979-05-27T07:32:00Z",
        "1979-05-27T00:32:00.999999-07:00",
        "1979-05-27 07:32:00Z",
        "1979-05-27t07:32:00",
        "1979-05-27",
        "07:32:00",
        "00:32:00.999999",
    ] {
        let TomlLiteralKind::DateTime(literal) = literal_kind(date_time) else {
            panic!("`{date_time}` must be a date-time");
        };
        assert_eq!(literal.text(), date_time);
    }
    assert!(matches!(literal_kind("'raw'"), TomlLiteralKind::String(_)));
    assert!(matches!(literal_kind("42"), TomlLiteralKind::Number(_)));
}

#[test]
fn numbers() {
    let integers = [
        ("42", 42),
        ("+17", 17),
        ("-17", -17),
        ("0", 0),
        ("1_000_000", 1_000_000),
        ("0xDEAD_beef", 0xdead_beef),
        ("0o755", 0o755),
        ("0b1101", 0b1101),
        ("9223372036854775807", i64::MAX),
    ];
    for (text, value) in integers {
        let number = number(text);
        assert!(!number.is_float(), "{text}");
        assert_eq!(number.as_i64(), Some(value), "{text}");
        assert_eq!(number.as_f64(), Some(value as f64), "{text}");
    }
    assert_eq!(number("9223372036854775808").as_i64(), None);

    let floats = [
        ("2.5", 2.5),
        ("-0.01", -0.01),
        ("5e+22", 5e22),
        ("1e06", 1e6),
        ("-2E-2", -2e-2),
        ("6.626e-34", 6.626e-34),
        ("224_617.445_991", 224_617.445_991),
        ("inf", f64::INFINITY),
        ("+inf", f64::INFINITY),
        ("-inf", f64::NEG_INFINITY),
    ];
    for (text, value) in floats {
        let number = number(text);
        assert!(number.is_float(), "{text}");
        assert_eq!(number.as_i64(), None, "{text}");
        assert_eq!(number.as_f64(), Some(value), "{text}");
    }
    assert!(number("-nan").as_f64().unwrap().is_nan());
}

#[test]
fn strings() {
    assert_eq!(string(r#""simple""#).unwrap(), "simple");
    assert_eq!(string(r#""""#).unwrap(), "");
    assert_eq!(
        string(r#""tab\tquote\"backslash\\newline\nunicode\u00E9\U0001F600""#).unwrap(),
        "tab\tquote\"backslash\\newline\nunicode\u{e9}\u{1F600}"
    );
    assert_eq!(string(r#""\b\f\r""#).unwrap(), "\u{8}\u{c}\r");
    assert_eq!(string(r#""bad \x escape""#), None);
    assert_eq!(string(r#""\uD800""#), None);
    assert_eq!(string(r#""\u12""#), None);
    assert_eq!(
        string(r"'C:\Users\nodejs\templates'").unwrap(),
        r"C:\Users\nodejs\templates"
    );
    assert_eq!(string("''").unwrap(), "");

    assert_eq!(
        string("\"\"\"\nRoses are red\nViolets are blue\"\"\"").unwrap(),
        "Roses are red\nViolets are blue"
    );
    assert_eq!(
        string("\"\"\"\r\nwindows\r\n\"\"\"").unwrap(),
        "windows\r\n"
    );
    assert_eq!(
        string("\"\"\"\nThe quick brown \\\n\n\n  fox jumps over \\\n    the lazy dog.\"\"\"")
            .unwrap(),
        "The quick brown fox jumps over the lazy dog."
    );
    assert_eq!(
        string("\"\"\"trailing \\   \n  space\"\"\"").unwrap(),
        "trailing space"
    );
    assert_eq!(string("\"\"\"no \\ newline\"\"\""), None);
    assert_eq!(
        string(r#""""Here are two quotation marks: "". Simple enough.""""#).unwrap(),
        r#"Here are two quotation marks: "". Simple enough."#
    );
    assert_eq!(string(r#"""""quoted""""""#).unwrap(), r#""quoted"""#);
    assert_eq!(
        string("'''\nThe first newline is\ntrimmed in raw strings.\n   All other whitespace\n   is preserved.\n'''").unwrap(),
        "The first newline is\ntrimmed in raw strings.\n   All other whitespace\n   is preserved.\n"
    );
    assert_eq!(
        string("''''That,' she said, 'is still pointless.''''").unwrap(),
        "'That,' she said, 'is still pointless.'"
    );
    assert_eq!(string(r#""""""""#).unwrap(), "");
}

#[test]
fn string_value_ranges() {
    let range = |text: &str| match literal_kind(text) {
        TomlLiteralKind::String(string) => {
            let range = string.value_range();
            (u32::from(range.start()), u32::from(range.end()))
        }
        kind => panic!("not a string: {kind:?}"),
    };
    assert_eq!(range(r#""abc""#), (1, 4));
    assert_eq!(range("'abc'"), (1, 4));
    assert_eq!(range(r#""""abc""""#), (3, 6));
    assert_eq!(range(r#""""a"""""#), (3, 5));
    assert_eq!(range("'''x'''"), (3, 4));
    assert_eq!(range(r#""abc"#), (1, 4));
    assert_eq!(range(r#""abc\""#), (1, 6));
    assert_eq!(range("\"\"\""), (3, 3));
    assert_eq!(range("\"\"\"\"\""), (3, 5));
    assert_eq!(range(r#"""#), (1, 1));
}

#[test]
fn unterminated_strings() {
    let file = parse("a = \"abc\nb = 'x\nc = \"esc\\\nd = 1\n");
    assert_eq!(
        file.entries()
            .map(|entry| string_value(&entry.value().unwrap()))
            .collect::<Vec<_>>(),
        [Some("abc".to_owned()), Some("x".to_owned()), None, None]
    );
    assert_eq!(file.entries().count(), 4);

    let file = parse("a = \"\"\"never closed\n[dependencies]\nfoo = 1\n");
    assert_eq!(file.entries().count(), 1);
    assert_eq!(file.tables().count(), 0);
}

#[test]
fn line_structure() {
    assert_eq!(
        errors("a = 1 b = 2\n"),
        [("expected a newline".to_owned(), "b = 2".to_owned())]
    );
    assert_eq!(
        errors("[a] b = 1\n"),
        [("expected a newline".to_owned(), "b = 1".to_owned())]
    );
    assert_eq!(errors("a =\n1\n").len(), 2);
    let file = parse("a\n= 1\n");
    assert_eq!(file.entries().count(), 1);
    assert_eq!(file.syntax_errors().len(), 2);
    // Value lines continue across newlines inside arrays only.
    parse_valid("a = [\n  1,\n  # comment\n  2,\n]\n");
    parse_valid("a = [ [ 1, 2 ], [\"a\", 'b'], [ { x = 1 } ] ]\n");
    parse_valid("a = 1\r\nb = 2 # comment\r\n[t]\r\nc = 3");
    parse_valid("");
    parse_valid("# only a comment");
}

#[test]
fn incomplete_entries_while_typing() {
    let expectations: &[(&str, &[(&str, &str)])] = &[
        ("[dependencies]\nserde\n", &[("expected `=`", "")]),
        ("[dependencies]\nserde =\n", &[("expected a value", "")]),
        ("[dependencies]\nserde = \"1", &[]),
        (
            "[dependencies]\nserde.\n",
            &[("expected a key", ""), ("expected `=`", "")],
        ),
        ("[dependencies]\nserde = {\n", &[("expected `}`", "")]),
        (
            "[dependencies]\nserde = { version = \"1\"\nlog = \"0.4\"\n",
            &[("expected `}`", "")],
        ),
        (
            "[dependencies]\nserde = { version = \"1\", \n",
            &[("expected `}`", "")],
        ),
        (
            "[dependencies]\nserde = { version }\n",
            &[("expected `=`", "")],
        ),
        (
            "[dependencies]\nserde = { version = }\n",
            &[("expected a value", "")],
        ),
        (
            "[dependencies]\nserde = { version = \"1\" features = [] }\n",
            &[("expected `,` or `}`", "")],
        ),
        (
            "[dependencies]\nserde = { , }\n",
            &[("expected a key", ",")],
        ),
        (
            "[features]\nfoo = [\"a\", \"b\"\nbar = []\n",
            &[("expected `]`", "")],
        ),
        (
            "[features]\nfoo = [\"a\" \"b\"]\n",
            &[("expected `,` or `]`", "")],
        ),
        ("[features]\nfoo = [,]\n", &[("expected a value", ",")]),
        ("foo = [1, 2\n", &[("expected `]`", "")]),
        ("x = { a = [1, 2 }\n", &[("expected `]`", "")]),
        ("x = [{ a = 1 ]\n", &[("expected `}`", "")]),
        ("[dependencies\nserde = \"1\"\n", &[("expected `]`", "")]),
        (
            "[\nserde = \"1\"\n",
            &[("expected a key", ""), ("expected `]`", "")],
        ),
        ("[[bin\nname = \"a\"\n", &[("expected `]]`", "")]),
        (
            "[[bin]\n",
            &[("expected `]]`", ""), ("expected a newline", "]")],
        ),
        ("[]\n", &[("expected a key", "")]),
        ("[dependencies.]\n", &[("expected a key", "")]),
        (
            "[dependencies]\n= \"1\"\n",
            &[("expected a key or a table header", "= \"1\"")],
        ),
        ("version = bar\n", &[("expected a value", "bar")]),
        ("version = 1.0.0\n", &[("expected a value", "1.0.0")]),
        ("name = ©\n", &[("expected a value", "©")]),
        (
            "ключ = 1\n",
            &[("expected a key or a table header", "ключ = 1")],
        ),
        ("a = \"\"\"x\"\"\" = 1\n", &[("expected a newline", "= 1")]),
        (
            "\"\"\"key\"\"\" = 1\n",
            &[("expected a key or a table header", "\"\"\"key\"\"\" = 1")],
        ),
    ];
    for (text, expected) in expectations {
        let expected: Vec<(String, String)> = expected
            .iter()
            .map(|(message, text)| (message.to_string(), text.to_string()))
            .collect();
        assert_eq!(errors(text), expected, "errors in:\n{text}");
    }
}

#[test]
fn recovery_keeps_following_entries() {
    let file = parse(
        "[dependencies]\nserde = { version = \"1\"\nlog = \"0.4\"\nrand = [\"a\"\ntokio = \"1\"\n[features]\ndefault = []\n",
    );
    let dependencies = table(&file, "dependencies");
    assert_eq!(
        entry_names(&dependencies),
        ["serde", "log", "rand", "tokio"]
    );
    assert_eq!(string_value(&entry(&dependencies, "tokio")).unwrap(), "1");
    let TomlValue::InlineTable(serde) = entry(&dependencies, "serde") else {
        panic!("serde must be an inline table");
    };
    assert_eq!(entry_names(&serde), ["version"]);
    assert_eq!(header_names(&file), ["dependencies", "features"]);
}

#[test]
fn every_prefix_parses_losslessly() {
    let is_trivia = |token: Option<SyntaxToken>| {
        token.is_some_and(|token| {
            TomlSyntaxKind::from_raw(token.kind()).is_some_and(TomlSyntaxKind::is_trivia)
        })
    };
    for manifest in [PACKAGE_MANIFEST, WORKSPACE_MANIFEST] {
        for (end, _) in manifest.char_indices() {
            let prefix = &manifest[..end];
            let file = parse(prefix);
            for node in file.syntax().descendants().skip(1) {
                assert!(
                    !is_trivia(node.first_token()) && !is_trivia(node.last_token()),
                    "{node:?} starts or ends with trivia in:\n{prefix}"
                );
            }
        }
    }
}

#[test]
fn garbage_parses_losslessly() {
    for text in [
        "]]]][[[[{{{}}}",
        "= = = . . , ,",
        "[[a]]]]\n[[",
        "a = [[[[[[\n",
        "a = {{{{\n",
        "\"\\",
        "'''",
        "\r\r\n\r",
        "#\r\n#\r",
        "a.b.c.\n.d",
        "x = 1979-05-27 \n",
        "x = 1979-05-27 07:3\n",
        "\u{feff}a = 1",
    ] {
        parse(text);
    }
}

#[test]
fn psi_factory() {
    let literal = TomlPsiFactory::create_literal("\"1.0.90\"").unwrap();
    assert_eq!(literal.syntax().text(), "\"1.0.90\"");

    let key_value =
        TomlPsiFactory::create_key_value("tokio = { version = \"1\", features = [\"full\"] }")
            .unwrap();
    assert_eq!(key_name(&key_value.key().unwrap()), "tokio");
    let TomlValue::InlineTable(inline_table) = key_value.value().unwrap() else {
        panic!("tokio must be an inline table");
    };
    assert_eq!(entry_names(&inline_table), ["version", "features"]);

    let key_value =
        TomlPsiFactory::create_key_value_with_value("features", "[\"a\", \"b\"]").unwrap();
    assert_eq!(string_array(&key_value.value().unwrap()), ["a", "b"]);

    let table = TomlPsiFactory::create_table("dependencies").unwrap();
    assert_eq!(table.syntax().text(), "[dependencies]");
    assert_eq!(table.entries().count(), 0);
    let header = TomlPsiFactory::create_table_header("target.'cfg(unix)'.dependencies").unwrap();
    assert_eq!(
        key_name(&header.key().unwrap()),
        "target.cfg(unix).dependencies"
    );

    let key = TomlPsiFactory::create_key("package.metadata").unwrap();
    assert_eq!(key.segments().count(), 2);
    let segment = TomlPsiFactory::create_key_segment("\"quoted key\"").unwrap();
    assert_eq!(segment.name().unwrap(), "quoted key");

    let array = TomlPsiFactory::create_array("\"a\", 1").unwrap();
    assert_eq!(array.elements().count(), 2);
    let inline_table =
        TomlPsiFactory::create_inline_table("version = \"1\", features = [\"full\"]").unwrap();
    assert_eq!(
        inline_table.syntax().text(),
        "{version = \"1\", features = [\"full\"]}"
    );

    let newline = TomlPsiFactory::create_newline().unwrap();
    assert_eq!(newline.kind(), TomlSyntaxKind::NEWLINE);
    assert_eq!(newline.text(), "\n");
    let whitespace = TomlPsiFactory::create_whitespace("  ").unwrap();
    assert_eq!(whitespace.kind(), TomlSyntaxKind::WHITESPACE);
    assert!(TomlPsiFactory::create_whitespace(" \n").is_none());
    assert!(TomlPsiFactory::create_whitespace("x").is_none());
    assert!(TomlPsiFactory::create_table("").is_some());
    assert!(TomlPsiFactory::create_literal("").is_none());
}
