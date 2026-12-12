//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/newProject/RsProjectTemplate.kt

use rover_base::bundle::RsBundle;
use rover_base::icons::{RsIcon, RsIcons};

use super::rs_package_name_validator::RsPackageNameValidator;

const PROC_MACRO_TEMPLATE_URL: &str =
    "https://github.com/intellij-rust/rust-procmacro-quickstart-template";
const WASM_PACK_TEMPLATE_URL: &str = "https://github.com/intellij-rust/wasm-pack-template";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsProjectTemplate {
    pub name: String,
    pub is_binary: bool,
    pub icon: RsIcon,
    pub kind: RsProjectTemplateKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsProjectTemplateKind {
    Generic(RsGenericTemplate),
    Custom(RsCustomTemplate),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsGenericTemplate {
    CargoBinaryTemplate,
    CargoLibraryTemplate,
}

#[allow(clippy::enum_variant_names)]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsCustomTemplate {
    ProcMacroTemplate,
    WasmPackTemplate,
    UserTemplate { url: String },
}

impl RsProjectTemplate {
    pub fn cargo_binary_template() -> RsProjectTemplate {
        RsProjectTemplate::generic(
            RsGenericTemplate::CargoBinaryTemplate,
            RsBundle::message("list.item.binary.application", &[]),
            true,
        )
    }

    pub fn cargo_library_template() -> RsProjectTemplate {
        RsProjectTemplate::generic(
            RsGenericTemplate::CargoLibraryTemplate,
            RsBundle::message("list.item.library", &[]),
            false,
        )
    }

    pub fn proc_macro_template() -> RsProjectTemplate {
        RsProjectTemplate::custom_with_kind(
            RsCustomTemplate::ProcMacroTemplate,
            RsBundle::message("list.item.procedural.macro", &[]),
        )
    }

    pub fn wasm_pack_template() -> RsProjectTemplate {
        RsProjectTemplate::custom_with_kind(
            RsCustomTemplate::WasmPackTemplate,
            RsBundle::message("list.item.webassembly.lib", &[]),
        )
    }

    pub fn custom(name: impl Into<String>, url: impl Into<String>) -> RsProjectTemplate {
        RsProjectTemplate::custom_with_kind(
            RsCustomTemplate::UserTemplate { url: url.into() },
            name.into(),
        )
    }

    pub fn validate_project_name(&self, crate_name: &str) -> Option<String> {
        RsPackageNameValidator::validate(crate_name, self.is_binary)
    }

    pub fn as_custom(&self) -> Option<&RsCustomTemplate> {
        match &self.kind {
            RsProjectTemplateKind::Custom(template) => Some(template),
            RsProjectTemplateKind::Generic(_) => None,
        }
    }

    fn generic(kind: RsGenericTemplate, name: String, is_binary: bool) -> RsProjectTemplate {
        RsProjectTemplate {
            name,
            is_binary,
            icon: RsIcons::RUST,
            kind: RsProjectTemplateKind::Generic(kind),
        }
    }

    fn custom_with_kind(kind: RsCustomTemplate, name: String) -> RsProjectTemplate {
        RsProjectTemplate {
            name,
            is_binary: false,
            icon: RsIcons::CARGO_GENERATE,
            kind: RsProjectTemplateKind::Custom(kind),
        }
    }
}

impl RsCustomTemplate {
    pub fn url(&self) -> &str {
        match self {
            RsCustomTemplate::ProcMacroTemplate => PROC_MACRO_TEMPLATE_URL,
            RsCustomTemplate::WasmPackTemplate => WASM_PACK_TEMPLATE_URL,
            RsCustomTemplate::UserTemplate { url } => url,
        }
    }

    pub fn short_link(&self) -> &str {
        let url = self.url();
        url.split_once("//").map_or(url, |(_, rest)| rest)
    }
}
