//! Drivers of the macro expansion and procedural macro attribute test bases.

use crate::harness::{
    ProcMacroAttributeTestBase, RsMacroExpansionTestBase, TestProcMacroAttribute,
};
use crate::hooks::engine_hooks;
use crate::json_runner::{Arg, DriverContext, Unsupported};

pub(super) fn macro_expansion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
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

pub(super) fn proc_macro_attribute_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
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
