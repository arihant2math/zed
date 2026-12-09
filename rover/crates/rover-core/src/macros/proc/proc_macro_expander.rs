//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/proc/ProcMacroExpander.kt

use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use indexmap::IndexMap;
use rover_base::openapiext::utils::is_unit_test_mode;
use rover_cargo::project::workspace::ProcMacroArtifact;
use rover_cargo::toolchain::rs_toolchain_base::RsToolchainBase;
use rover_syntax::builder::PsiBuilder;
use rover_syntax::parser::create_rust_psi_builder;
use semver::Version;
use smol_str::SmolStr;

use super::pro_macro_expander_version::ProMacroExpanderVersion;
use super::proc_macro_application_service::ProcMacroApplicationService;
use super::proc_macro_server_pool::{ProcMacroServerPool, RequestSendError};
use super::process_aborted_exception::ProcessAbortedException;
use super::request::{ExpnGlobals, Request};
use super::response::Response;
use crate::macros::range_map::{MappedText, RangeMap};
use crate::macros::tt::{FlatTree, MappedSubtree, Subtree, TokenTreeParserExt};

/// A procedural macro definition: the macro name and the compiled proc macro library.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsProcMacroData {
    pub name: SmolStr,
    pub artifact: ProcMacroArtifact,
}

/// An error of procedural macro expansion.
#[derive(Debug, Clone, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ProcMacroExpansionError {
    /// An error occurred on the proc macro expander side. This usually means a panic in a
    /// proc macro.
    #[error("ProcMacroExpansionError.ServerSideError(message = \"{0}\")")]
    ServerSideError(String),
    /// The proc macro expander process exited before answering the request. This can indicate
    /// an issue with the procedural macro (a segfault or `std::process::exit()` call) or with
    /// the expander process itself, e.g. it was killed by a user or OOM-killed.
    #[error("ProcMacroExpansionError.ProcessAborted")]
    ProcessAborted(i32),
    /// An I/O error while communicating with the proc macro expander (including OS errors and
    /// JSON serialization errors). The error is logged.
    #[error("ProcMacroExpansionError.IOExceptionThrown")]
    IoExceptionThrown,
    /// The expander did not answer in time; the timeout is in milliseconds.
    #[error("ProcMacroExpansionError.Timeout")]
    Timeout(u64),
    #[error("ProcMacroExpansionError.UnsupportedExpanderVersion")]
    UnsupportedExpanderVersion(i32),
    #[error("ProcMacroExpansionError.CantRunExpander")]
    CantRunExpander,
    #[error("ProcMacroExpansionError.ExecutableNotFound")]
    ExecutableNotFound,
    #[error("ProcMacroExpansionError.ProcMacroExpansionIsDisabled")]
    ProcMacroExpansionIsDisabled,
}

const INTELLIJ_RUST_NATIVE_HELPER: &str = "intellij-rust-native-helper";

static MIN_RUSTC_VERSION_WITH_EXPANDER_VERSION_CHECK: LazyLock<Version> =
    LazyLock::new(|| Version::new(1, 70, 0));

/// Expands procedural macros out of process via a [`ProcMacroServerPool`].
#[derive(Debug, Clone)]
pub struct ProcMacroExpander {
    toolchain: Option<Arc<dyn RsToolchainBase>>,
    server: Option<Arc<ProcMacroServerPool>>,
    timeout: Duration,
    is_enabled: bool,
}

impl ProcMacroExpander {
    pub const EXPANDER_VERSION: i32 = 11;

    /// The default of the `org.rust.macros.proc.timeout` registry key.
    pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(20_000);

    pub fn new(
        toolchain: Option<Arc<dyn RsToolchainBase>>,
        server: Option<Arc<ProcMacroServerPool>>,
        timeout: Duration,
    ) -> ProcMacroExpander {
        let is_enabled = server.is_some() || ProcMacroApplicationService::is_any_enabled();
        ProcMacroExpander {
            toolchain,
            server,
            timeout,
            is_enabled,
        }
    }

    /// The expander for a crate of a Cargo project with the given toolchain, real rustc
    /// version and proc macro expander executable.
    pub fn for_cargo_project(
        service: &ProcMacroApplicationService,
        toolchain: Option<Arc<dyn RsToolchainBase>>,
        rustc_version: Option<&Version>,
        proc_macro_expander_path: Option<&Path>,
    ) -> ProcMacroExpander {
        let server = match (&toolchain, rustc_version, proc_macro_expander_path) {
            (Some(toolchain), Some(rustc_version), Some(proc_macro_expander_path)) => {
                let needs_version_check =
                    *rustc_version >= *MIN_RUSTC_VERSION_WITH_EXPANDER_VERSION_CHECK;
                service.get_server(toolchain, needs_version_check, proc_macro_expander_path)
            }
            _ => None,
        };
        ProcMacroExpander::new(toolchain, server, ProcMacroExpander::DEFAULT_TIMEOUT)
    }

    fn server_or_err(&self) -> Result<&ProcMacroServerPool, ProcMacroExpansionError> {
        self.server.as_deref().ok_or(if self.is_enabled {
            ProcMacroExpansionError::ExecutableNotFound
        } else {
            ProcMacroExpansionError::ProcMacroExpansionIsDisabled
        })
    }

    /// Expands `def` with the given macro call body and returns the expansion text mapped to
    /// the call body.
    ///
    /// `macro_call_body` is a builder over the call body text with doc comments already
    /// lowered to `#[doc]` attributes, and `macro_call_body_ranges` maps the text of the builder
    /// to the call body. `attr` is the attribute part of an attribute macro call.
    pub fn expand_lowered_macro_as_text_with_err(
        &self,
        def: &RsProcMacroData,
        mut macro_call_body: PsiBuilder,
        macro_call_body_ranges: &RangeMap,
        attr: Option<&MappedText>,
        env: &IndexMap<String, String>,
    ) -> Result<(String, RangeMap), ProcMacroExpansionError> {
        let server = self.server_or_err()?;

        let MappedSubtree {
            subtree: macro_call_body_tt,
            token_map: macro_call_body_token_map,
        } = macro_call_body.parse_subtree(0, 0);

        let (attr_subtree, merged_token_map, merged_ranges) = match attr {
            Some(attr_text) => {
                let start_offset = macro_call_body_ranges
                    .ranges()
                    .iter()
                    .max_by_key(|it| it.dst_offset)
                    .map_or(0, |it| it.dst_end_offset() + 1);
                let mut ranges = macro_call_body_ranges.ranges().to_vec();
                ranges.extend(
                    attr_text
                        .ranges
                        .ranges()
                        .iter()
                        .map(|it| it.dst_shift_right(start_offset)),
                );
                let MappedSubtree { subtree, token_map } = create_rust_psi_builder(&attr_text.text)
                    .parse_subtree(start_offset, macro_call_body_token_map.map.len() as i32);
                (
                    Some(Subtree::new(None, subtree.token_trees)),
                    macro_call_body_token_map.merge(&token_map),
                    RangeMap::new(ranges),
                )
            }
            None => (
                None,
                macro_call_body_token_map,
                macro_call_body_ranges.clone(),
            ),
        };

        let lib = def.artifact.path.to_string_lossy();
        let expansion = self.expand_macro_as_tt_with_err_internal(
            server,
            &macro_call_body_tt,
            attr_subtree.as_ref(),
            &def.name,
            &lib,
            env,
        )?;
        let (text, ranges) = MappedSubtree::new(expansion, merged_token_map).to_mapped_text();
        Ok((text, merged_ranges.map_all(&ranges)))
    }

    pub fn expand_macro_as_tt_with_err(
        &self,
        macro_call_body: &Subtree,
        attributes: Option<&Subtree>,
        macro_name: &str,
        lib: &str,
        env: &IndexMap<String, String>,
    ) -> Result<Subtree, ProcMacroExpansionError> {
        let server = self.server_or_err()?;
        self.expand_macro_as_tt_with_err_internal(
            server,
            macro_call_body,
            attributes,
            macro_name,
            lib,
            env,
        )
    }

    fn expand_macro_as_tt_with_err_internal(
        &self,
        server: &ProcMacroServerPool,
        macro_call_body: &Subtree,
        attributes: Option<&Subtree>,
        macro_name: &str,
        lib: &str,
        env: &IndexMap<String, String>,
    ) -> Result<Subtree, ProcMacroExpansionError> {
        let to_remote = |path: &str| match &self.toolchain {
            Some(toolchain) => toolchain.to_remote_path(path),
            None => path.to_owned(),
        };
        let remote_lib = to_remote(lib);
        let env_mapped: IndexMap<&str, String> = env
            .iter()
            .map(|(k, v)| (k.as_str(), to_remote(v)))
            .collect();
        let version = server
            .request_expander_version()
            .map_err(|e| self.to_proc_macro_expansion_error(e))?;
        let request = Request::ExpandMacro {
            macro_body: FlatTree::from_subtree(macro_call_body, version),
            macro_name: macro_name.to_owned(),
            attributes: attributes.map(|it| FlatTree::from_subtree(it, version)),
            lib: remote_lib,
            env: env_mapped
                .iter()
                .map(|(k, v)| vec![(*k).to_owned(), v.clone()])
                .collect(),
            current_dir: env_mapped.get("CARGO_MANIFEST_DIR").cloned(),
            has_global_spans: (version >= ProMacroExpanderVersion::HasGlobalSpans)
                .then_some(ExpnGlobals::UNSPECIFIED),
        };
        let response = server
            .send(request, self.timeout)
            .map_err(|e| self.to_proc_macro_expansion_error(e))?;
        let Response::ExpandMacro(expansion) = response else {
            tracing::error!("Unexpected response to an `ExpandMacro` request: {response:?}");
            return Err(ProcMacroExpansionError::IoExceptionThrown);
        };
        match expansion {
            Ok(flat_tree) => flat_tree.to_token_tree(version).map_err(|e| {
                tracing::error!("Malformed token tree from `{INTELLIJ_RUST_NATIVE_HELPER}`: {e}");
                ProcMacroExpansionError::IoExceptionThrown
            }),
            Err(panic) => Err(ProcMacroExpansionError::ServerSideError(panic.message)),
        }
    }

    fn to_proc_macro_expansion_error(&self, error: RequestSendError) -> ProcMacroExpansionError {
        match error {
            RequestSendError::Timeout => {
                ProcMacroExpansionError::Timeout(self.timeout.as_millis() as u64)
            }
            RequestSendError::ProcessCreation(e) => {
                tracing::warn!("Failed to run `{INTELLIJ_RUST_NATIVE_HELPER}` process: {e}");
                ProcMacroExpansionError::CantRunExpander
            }
            RequestSendError::Io(e) => match ProcessAbortedException::of(&e) {
                Some(aborted) => ProcMacroExpansionError::ProcessAborted(aborted.exit_code),
                None => {
                    if !is_unit_test_mode() {
                        tracing::error!(
                            "Error communicating with `{INTELLIJ_RUST_NATIVE_HELPER}` process: {e}"
                        );
                    }
                    ProcMacroExpansionError::IoExceptionThrown
                }
            },
            RequestSendError::UnknownVersion(version) => {
                ProcMacroExpansionError::UnsupportedExpanderVersion(version)
            }
        }
    }
}
