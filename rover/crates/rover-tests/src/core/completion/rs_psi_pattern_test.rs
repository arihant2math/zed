//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsPsiPatternTest.kt

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_ide::framework::find_element_at;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsLitExpr, RsMetaItem};
use rover_syntax::red::SyntaxElement;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};

use crate::engine::resolve::rust_root;

/// The type of the elements a pattern captures, `T` of `findElementInEditor<T>()`.
#[derive(Clone, Copy)]
enum Capture {
    PsiElement,
    RsMetaItem,
    RsLitExpr,
}

/// The `RsPsiPattern` member named by `arg`, a property like `RsPsiPattern.onStruct` or a call
/// like `RsPsiPattern.anyCfgKeyValueFlag("panic")`.
fn pattern_of(arg: &Arg) -> Option<(DbPsiPattern, Capture)> {
    match arg {
        Arg::Symbol { name } => property(name.strip_prefix("RsPsiPattern.")?),
        Arg::Call { callee, args } => {
            let args = args.iter().map(Arg::as_str).collect::<Option<Vec<_>>>()?;
            call(callee.strip_prefix("RsPsiPattern.")?, &args)
        }
        _ => None,
    }
}

fn property(name: &str) -> Option<(DbPsiPattern, Capture)> {
    let (pattern, capture) = match name {
        "onCrate" => return Some((RsPsiPattern::on_crate(), Capture::PsiElement)),
        "onStruct" => (RsPsiPattern::on_struct(), Capture::PsiElement),
        "onEnum" => (RsPsiPattern::on_enum(), Capture::PsiElement),
        "onEnumVariant" => (RsPsiPattern::on_enum_variant(), Capture::PsiElement),
        "onFn" => (RsPsiPattern::on_fn(), Capture::PsiElement),
        "onMod" => (RsPsiPattern::on_mod(), Capture::PsiElement),
        "onStatic" => (RsPsiPattern::on_static(), Capture::PsiElement),
        "onStaticMut" => (RsPsiPattern::on_static_mut(), Capture::PsiElement),
        "onMacro" => (RsPsiPattern::on_macro(), Capture::PsiElement),
        "onTupleStruct" => (RsPsiPattern::on_tuple_struct(), Capture::PsiElement),
        "onExternBlock" => (RsPsiPattern::on_extern_block(), Capture::PsiElement),
        "onExternBlockDecl" => (RsPsiPattern::on_extern_block_decl(), Capture::PsiElement),
        "onAnyItem" => (RsPsiPattern::on_any_item(), Capture::PsiElement),
        "onExternCrate" => (RsPsiPattern::on_extern_crate(), Capture::PsiElement),
        "onTrait" => (RsPsiPattern::on_trait(), Capture::PsiElement),
        "onTestFn" => (RsPsiPattern::on_test_fn(), Capture::PsiElement),
        "onStructLike" => (RsPsiPattern::on_struct_like(), Capture::PsiElement),
        "onStatementBeginning" => (RsPsiPattern::on_statement_beginning(), Capture::PsiElement),
        "inAnyLoop" => (RsPsiPattern::in_any_loop(), Capture::PsiElement),
        "rootMetaItem" => (RsPsiPattern::root_meta_item(), Capture::RsMetaItem),
        "derivedTraitMetaItem" => (RsPsiPattern::derived_trait_meta_item(), Capture::RsMetaItem),
        "nonStdOuterAttributeMetaItem" => (
            RsPsiPattern::non_std_outer_attribute_meta_item(),
            Capture::RsMetaItem,
        ),
        "anyCfgCondition" => (RsPsiPattern::any_cfg_condition(), Capture::RsMetaItem),
        "includeMacroLiteral" => (RsPsiPattern::include_macro_literal(), Capture::RsLitExpr),
        "pathAttrLiteral" => (RsPsiPattern::path_attr_literal(), Capture::RsLitExpr),
        "anyCfgFeature" => (RsPsiPattern::any_cfg_feature(), Capture::RsLitExpr),
        _ => return None,
    };
    Some((pattern.into(), capture))
}

fn call(name: &str, args: &[&str]) -> Option<(DbPsiPattern, Capture)> {
    let (pattern, capture) = match (name, args) {
        ("onStatementBeginning", start_words) => (
            RsPsiPattern::on_statement_beginning_with_start_words(start_words),
            Capture::PsiElement,
        ),
        ("anyCfgKeyValueFlag", [flag]) => (
            RsPsiPattern::any_cfg_key_value_flag(flag),
            Capture::RsLitExpr,
        ),
        ("insideAnyCfgFlagValue", [flag]) => (
            RsPsiPattern::inside_any_cfg_flag_value(flag),
            Capture::PsiElement,
        ),
        _ => return None,
    };
    Some((pattern.into(), capture))
}

/// `findElementInEditor<T>()`.
#[track_caller]
fn find_element_in_editor(fixture: &TestFixture, capture: Capture) -> SyntaxElement {
    let offset = fixture.find_marker("^").offset;
    let root = rust_root(fixture.db(), fixture.file_id()).expect("a Rust file");
    let leaf = find_element_at(&root, offset).expect("an element at the marker");
    let node = match capture {
        Capture::PsiElement => return SyntaxElement::Token(leaf),
        Capture::RsMetaItem => leaf
            .parent_ancestors()
            .find_map(RsMetaItem::cast)
            .map(|it| it.syntax().clone()),
        Capture::RsLitExpr => leaf
            .parent_ancestors()
            .find_map(RsLitExpr::cast)
            .map(|it| it.syntax().clone()),
    };
    SyntaxElement::Node(
        node.unwrap_or_else(|| panic!("No element of the captured type at `{leaf}`")),
    )
}

/// `testPattern(code, pattern)` and `testPatternNegative(code, pattern)`.
#[track_caller]
fn check_pattern(
    fixture: &mut TestFixture,
    code: &str,
    pattern: &DbPsiPattern,
    capture: Capture,
    expected: bool,
) {
    fixture.inline_main(code);
    let element = find_element_in_editor(fixture, capture);
    assert_eq!(
        pattern.accepts(fixture.db(), &element),
        expected,
        "{pattern:?} on `{element}`"
    );
}

/// `testAttributePattern` also checks the attribute `#[foo]` wrapped into
/// `#[cfg_attr(unix, foo)]`.
fn with_cfg_attr(code: &str) -> String {
    const CFG_ATTR_PREFIX: &str = "cfg_attr(unix, ";
    code.replace("#![foo]", &format!("#![{CFG_ATTR_PREFIX}foo)]"))
        .replace("#[foo]", &format!("#[{CFG_ATTR_PREFIX}foo)]"))
        .replace("//^", &format!("{}//^", " ".repeat(CFG_ATTR_PREFIX.len())))
}

/// `testPattern`, `testPatternNegative` and `testAttributePattern`.
fn test_pattern(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let code = call.string(0)?.to_owned();
    let arg = call
        .positional()
        .get(1)
        .copied()
        .ok_or_else(|| Unsupported::new(format!("`{}` without a pattern", call.callee)))?;
    let (pattern, capture) =
        pattern_of(arg).ok_or_else(|| Unsupported::new(format!("unknown pattern {arg:?}")))?;
    let callee = call.callee.as_str();
    ctx.base().run(|fixture| match callee {
        "testPatternNegative" => check_pattern(fixture, &code, &pattern, capture, false),
        "testAttributePattern" => {
            check_pattern(fixture, &code, &pattern, capture, true);
            check_pattern(fixture, &with_cfg_attr(&code), &pattern, capture, true);
        }
        _ => check_pattern(fixture, &code, &pattern, capture, true),
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    for callee in ["testPattern", "testPatternNegative", "testAttributePattern"] {
        runner.register("RsPsiPatternTest", callee, test_pattern);
    }
}
