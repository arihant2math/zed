//! Drivers of the name resolution, type inference, dataflow and macro graph test bases.

use crate::harness::{
    MirDataflowTestBase, RsAdjustmentTestBase, RsControlFlowGraphTestBase, RsLivenessTestBase,
    RsMacroGraphBuilderTestBase, RsMacroGraphWalkerTestBase, RsMemoryCategorizationTestBase,
    RsNeedsDropTestBase, RsResolveTestBase, RsShortTypeRenderingTestBase,
    RsTyTraitObjectRegionTestBase, RsTypificationTestBase,
};
use crate::hooks::{MirDataflowAnalysis, TypeRenderMode};
use crate::json_runner::{Arg, DriverContext, Unsupported};
use crate::rainbow::RsRainbowVisitorTestBase;

pub(super) fn resolve_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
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
pub(super) fn file_path_resolve_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsResolveTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .stub_only_resolve(ctx.call.string(0)?);
    Ok(())
}

/// `RsStdlibResolveTest.resolveDeriveTraits`: each derivable std trait, by name and by full
/// path, resolves into its source file in `core`.
pub(super) fn resolve_derive_traits_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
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

pub(super) fn multi_resolve_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsResolveTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check_multi_resolve(ctx.call.string(0)?);
    Ok(())
}

pub(super) fn typification_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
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

pub(super) fn index_type_inference_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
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

pub(super) fn type_resolving_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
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

pub(super) fn short_type_rendering_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsShortTypeRenderingTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .test_short_type_expr(ctx.call.string(0)?);
    Ok(())
}

pub(super) fn adjustment_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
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

pub(super) fn memory_categorization_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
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

pub(super) fn liveness_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsLivenessTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check(ctx.call.string(0)?);
    Ok(())
}

pub(super) fn needs_drop_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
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

pub(super) fn rainbow_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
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

pub(super) fn ty_trait_object_region_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsTyTraitObjectRegionTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_test(ctx.call.string(0)?);
    Ok(())
}

/// `MirDataflowTestBase.doTest(code, mir)`.
pub(super) fn mir_dataflow_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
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

pub(super) fn control_flow_graph_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsControlFlowGraphTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .test_cfg(ctx.call.string(0)?, ctx.call.string(1)?);
    Ok(())
}

/// `RsMacroGraphBuilderTest.check(code, expectedIndented)`.
pub(super) fn macro_graph_builder_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsMacroGraphBuilderTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check(ctx.call.string(0)?, ctx.call.string(1)?);
    Ok(())
}

/// `RsMacroGraphWalkerTest.check(code, hashSetOf(FragmentKind.Expr, ...))`.
pub(super) fn macro_graph_walker_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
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
