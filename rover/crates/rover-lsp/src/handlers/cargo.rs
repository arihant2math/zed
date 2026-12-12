//! The Cargo projects, the external linter and the toolchain: the `rover/cargo/*`,
//! `rover/linter/*` and `rover/toolchain/*` requests and the commands of the server.

use lsp_types as lsp;
use lsp_types::request as req;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::handlers::{Handled, LspError, RequestContext, SyncContext};
use crate::protocol::{
    CargoAttach, CargoAttachCandidates, CargoAttachResult, CargoDetach, CargoDetachResult,
    CargoModifyFeatures, CargoModifyFeaturesParams, CargoModifyFeaturesResult, CargoProfiles,
    CargoProfilesParams, CargoRefresh, CargoRefreshParams, CargoRefreshResult, CargoResetFeatures,
    CargoResetFeaturesParams, CargoRunTarget, CargoRunTargetParams, CargoWorkspace,
    CargoWorkspaceParams, EmptyParams, LinterConfigure, LinterConfigureParams,
    LinterConfigureResult, LinterStatusNotification, LinterStatusRequest, ManifestParams,
    REFRESH_CARGO_COMMAND, TOGGLE_CARGO_FEATURE_COMMAND, ToggleCargoFeatureArgs,
    ToolchainConfigure, ToolchainConfigureParams, ToolchainConfigureResult,
};
use crate::transport::error_code;

pub(crate) fn workspace(
    cx: &RequestContext<'_, '_>,
    _params: CargoWorkspaceParams,
) -> Handled<CargoWorkspace> {
    Ok(cx.hooks.cargo_workspace(cx.db))
}

pub(crate) fn refresh(cx: &SyncContext<'_>, params: CargoRefreshParams) -> Handled<CargoRefresh> {
    Ok(CargoRefreshResult {
        started: cx
            .hooks
            .refresh_cargo(cx.db, params.manifest_path.as_deref()),
    })
}

pub(crate) fn attach(cx: &SyncContext<'_>, params: ManifestParams) -> Handled<CargoAttach> {
    Ok(
        match cx.hooks.attach_cargo_project(cx.db, &params.manifest_path) {
            Ok(()) => CargoAttachResult {
                attached: true,
                error: None,
            },
            Err(error) => CargoAttachResult {
                attached: false,
                error: Some(error),
            },
        },
    )
}

pub(crate) fn detach(cx: &SyncContext<'_>, params: ManifestParams) -> Handled<CargoDetach> {
    Ok(CargoDetachResult {
        detached: cx.hooks.detach_cargo_project(cx.db, &params.manifest_path),
    })
}

pub(crate) fn modify_features(
    cx: &SyncContext<'_>,
    params: CargoModifyFeaturesParams,
) -> Handled<CargoModifyFeatures> {
    if params.exclusive {
        cx.hooks
            .reset_features(cx.db, &params.manifest_path, Some(&params.package_id));
    }
    Ok(CargoModifyFeaturesResult {
        applied: cx.hooks.modify_features(
            cx.db,
            &params.manifest_path,
            &params.package_id,
            &params.features,
            params.state,
        ),
    })
}

pub(crate) fn reset_features(
    cx: &SyncContext<'_>,
    params: CargoResetFeaturesParams,
) -> Handled<CargoResetFeatures> {
    Ok(CargoModifyFeaturesResult {
        applied: cx.hooks.reset_features(
            cx.db,
            &params.manifest_path,
            params.package_id.as_deref(),
        ),
    })
}

pub(crate) fn attach_candidates(
    cx: &SyncContext<'_>,
    _params: EmptyParams,
) -> Handled<CargoAttachCandidates> {
    Ok(cx.hooks.cargo_attach_candidates(cx.db))
}

pub(crate) fn run_target(
    cx: &RequestContext<'_, '_>,
    params: CargoRunTargetParams,
) -> Handled<CargoRunTarget> {
    Ok(cx.hooks.run_target(cx.db, &params))
}

pub(crate) fn profiles(
    cx: &RequestContext<'_, '_>,
    params: CargoProfilesParams,
) -> Handled<CargoProfiles> {
    Ok(cx.hooks.cargo_profiles(cx.db, &params.manifest_path))
}

pub(crate) fn linter_status(
    cx: &SyncContext<'_>,
    _params: EmptyParams,
) -> Handled<LinterStatusRequest> {
    Ok(cx.state.linter.lock().status())
}

pub(crate) fn linter_configure(
    cx: &SyncContext<'_>,
    params: LinterConfigureParams,
) -> Handled<LinterConfigure> {
    let (options, status) = {
        let mut linter = cx.state.linter.lock();
        if let Some(tool) = params.tool {
            linter.options.tool = tool;
        }
        if let Some(run_on_the_fly) = params.run_on_the_fly {
            linter.options.run_on_the_fly = run_on_the_fly;
        }
        (linter.options.clone(), linter.params())
    };
    cx.hooks.configure_linter(cx.db, &options);
    cx.state.notifier.notify::<LinterStatusNotification>(status);
    Ok(LinterConfigureResult {
        tool: options.tool,
        run_on_the_fly: options.run_on_the_fly,
    })
}

pub(crate) fn toolchain_configure(
    cx: &SyncContext<'_>,
    params: ToolchainConfigureParams,
) -> Handled<ToolchainConfigure> {
    let configured = cx.hooks.configure_toolchain(
        cx.db,
        params.toolchain_path.as_deref(),
        params.explicit_path_to_stdlib.as_deref(),
    );
    Ok(match configured {
        Ok(()) => ToolchainConfigureResult {
            valid: true,
            error: None,
        },
        Err(error) => ToolchainConfigureResult {
            valid: false,
            error: Some(error),
        },
    })
}

fn argument<T: DeserializeOwned>(command: &str, arguments: &[Value]) -> anyhow::Result<T> {
    let invalid = |message: String| LspError {
        code: error_code::INVALID_PARAMS,
        message,
    };
    let argument = arguments
        .first()
        .ok_or_else(|| invalid(format!("`{command}` takes an argument")))?;
    serde_json::from_value(argument.clone())
        .map_err(|error| invalid(format!("invalid argument of `{command}`: {error}")).into())
}

pub(crate) fn execute_command(
    cx: &SyncContext<'_>,
    params: lsp::ExecuteCommandParams,
) -> Handled<req::ExecuteCommand> {
    match params.command.as_str() {
        TOGGLE_CARGO_FEATURE_COMMAND => {
            let args: ToggleCargoFeatureArgs = argument(&params.command, &params.arguments)?;
            let toggled = cx.hooks.toggle_cargo_feature(cx.db, &args);
            Ok(Some(Value::Bool(toggled)))
        }
        REFRESH_CARGO_COMMAND => {
            let manifest_path = params
                .arguments
                .first()
                .and_then(|argument| argument.get("manifestPath"))
                .and_then(Value::as_str);
            let started = cx.hooks.refresh_cargo(cx.db, manifest_path);
            Ok(Some(Value::Bool(started)))
        }
        command => cx.hooks.execute_command(cx.db, command, &params.arguments),
    }
}
