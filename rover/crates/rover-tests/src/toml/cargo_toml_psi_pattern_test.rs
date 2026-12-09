//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/CargoTomlPsiPatternTest.kt

use rover_core::lang_core::DbPsiPattern;
use rover_db::RoverDb;
use rover_ide::framework::action::find_element_at;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::pattern::PsiPattern;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{TomlKeySegment, TomlKeyValue, TomlLiteral};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;
use rover_toml::toml::cargo_toml_psi_pattern::CargoTomlPsiPattern;

/// The type of the elements a pattern captures, `T` of `findElementInEditor<T>()`.
#[derive(Clone, Copy)]
enum Capture {
    PsiElement,
    TomlKeySegment,
    TomlKeyValue,
    TomlLiteral,
}

enum Pattern {
    InCargoToml(DbPsiPattern),
    Syntax(PsiPattern),
}

impl Pattern {
    fn accepts(&self, db: &RoverDb, element: &SyntaxElement) -> bool {
        match self {
            Pattern::InCargoToml(pattern) => pattern.accepts(db, element),
            Pattern::Syntax(pattern) => pattern.accepts(element),
        }
    }
}

/// The pattern of a `CargoTomlPsiPattern` member, a property or a call like
/// `dependencyProperty("features")`.
fn pattern_of(arg: &Arg) -> Option<(Pattern, Capture)> {
    match arg {
        Arg::Code { text } => {
            let (pattern, capture) = pattern(text)?;
            Some((Pattern::InCargoToml(pattern), capture))
        }
        Arg::Call { callee, args } => match (callee.as_str(), args.as_slice()) {
            ("CargoTomlPsiPattern.dependencyProperty", [name]) => Some((
                Pattern::Syntax(CargoTomlPsiPattern::dependency_property(name.as_str()?)),
                Capture::TomlKeyValue,
            )),
            _ => None,
        },
        _ => None,
    }
}

fn pattern(name: &str) -> Option<(DbPsiPattern, Capture)> {
    Some(match name {
        "inKey" => (CargoTomlPsiPattern::in_key(), Capture::PsiElement),
        "onDependencyKey" => (
            CargoTomlPsiPattern::on_dependency_key(),
            Capture::TomlKeySegment,
        ),
        "inDependencyKeyValue" => (
            CargoTomlPsiPattern::in_dependency_key_value(),
            Capture::PsiElement,
        ),
        "onSpecificDependencyHeaderKey" => (
            CargoTomlPsiPattern::on_specific_dependency_header_key(),
            Capture::TomlKeySegment,
        ),
        "inSpecificDependencyHeaderKey" => (
            CargoTomlPsiPattern::in_specific_dependency_header_key(),
            Capture::PsiElement,
        ),
        "inSpecificDependencyKeyValue" => (
            CargoTomlPsiPattern::in_specific_dependency_key_value(),
            Capture::PsiElement,
        ),
        "workspacePath" => (CargoTomlPsiPattern::workspace_path(), Capture::TomlLiteral),
        "packageWorkspacePath" => (
            CargoTomlPsiPattern::package_workspace_path(),
            Capture::TomlLiteral,
        ),
        "path" => (CargoTomlPsiPattern::path(), Capture::TomlLiteral),
        "buildPath" => (CargoTomlPsiPattern::build_path(), Capture::TomlLiteral),
        "onFeatureDependencyLiteral" => (
            CargoTomlPsiPattern::on_feature_dependency_literal(),
            Capture::TomlLiteral,
        ),
        "onDependencyPackageFeature" => (
            CargoTomlPsiPattern::on_dependency_package_feature(),
            Capture::TomlLiteral,
        ),
        "dependencyGitUrl" => (
            CargoTomlPsiPattern::dependency_git_url(),
            Capture::TomlLiteral,
        ),
        "packageUrl" => (CargoTomlPsiPattern::package_url(), Capture::TomlLiteral),
        "inDependencyTableKey" => (
            CargoTomlPsiPattern::in_dependency_table_key(),
            Capture::PsiElement,
        ),
        _ => return None,
    })
}

/// `findElementInEditor<T>()`.
#[track_caller]
fn find_element_in_editor(fixture: &TestFixture, capture: Capture) -> SyntaxElement {
    let offset = fixture.find_marker("^").offset;
    let file = fixture
        .db()
        .parse_toml_file(fixture.file_id())
        .expect("a TOML file");
    let leaf = find_element_at(file.syntax(), offset).expect("an element at the marker");
    let node = match capture {
        Capture::PsiElement => return SyntaxElement::Token(leaf),
        Capture::TomlKeySegment => leaf
            .parent_ancestors()
            .find_map(TomlKeySegment::cast)
            .map(|it| it.syntax().clone()),
        Capture::TomlKeyValue => leaf
            .parent_ancestors()
            .find_map(TomlKeyValue::cast)
            .map(|it| it.syntax().clone()),
        Capture::TomlLiteral => leaf
            .parent_ancestors()
            .find_map(TomlLiteral::cast)
            .map(|it| it.syntax().clone()),
    };
    SyntaxElement::Node(node.expect("an element of the captured type at the marker"))
}

/// `testPattern(pattern, code, fileName)` and `testPatternNegative(pattern, code)`.
fn test_pattern(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let arg = call
        .positional()
        .first()
        .copied()
        .ok_or_else(|| Unsupported::new("`testPattern` without a pattern"))?;
    let (pattern, capture) =
        pattern_of(arg).ok_or_else(|| Unsupported::new(format!("unknown pattern {arg:?}")))?;
    let code = trim_indent(call.string(1)?);
    let file_name = call
        .named("fileName")
        .and_then(|it| it.as_str())
        .unwrap_or("Cargo.toml");
    let expected = call.callee == "testPattern";
    ctx.base().run(|fixture| {
        fixture.inline_file(&code, file_name);
        let element = find_element_in_editor(fixture, capture);
        assert_eq!(pattern.accepts(fixture.db(), &element), expected);
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    for callee in ["testPattern", "testPatternNegative"] {
        runner.register("CargoTomlPsiPatternTest", callee, test_pattern);
        runner.register_non_literal("CargoTomlPsiPatternTest", callee, test_pattern);
    }
}
