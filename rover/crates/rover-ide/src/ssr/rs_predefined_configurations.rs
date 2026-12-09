//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/ssr/RsPredefinedConfigurations.kt

use rover_base::bundle::RsBundle;
use rover_base::constants::RsFileType;

use crate::ssr::Configuration;

pub struct RsPredefinedConfigurations;

impl RsPredefinedConfigurations {
    const STRUCT_TYPE: &'static str = "Rust/Structs";
    const DECLARATIONS_TYPE: &'static str = "Rust/Declarations";

    fn search_template(
        name: String,
        ref_name: &str,
        pattern: &str,
        category: &str,
    ) -> Configuration {
        Configuration::new(name, ref_name, pattern, category, RsFileType::NAME)
    }

    pub fn create_predefined_templates() -> Vec<Configuration> {
        vec![
            // Declarations
            Self::search_template(
                RsBundle::message("constants.equal.to.1", &[]),
                "constants = 1",
                "const 'Name\\: '_t = 1;",
                Self::DECLARATIONS_TYPE,
            ),
            // Structs
            Self::search_template(
                RsBundle::message("structs.deriving.default", &[]),
                "structs deriving default",
                "#[derive(Default)]\nstruct 'Name",
                Self::STRUCT_TYPE,
            ),
            Self::search_template(
                RsBundle::message("structs.with.a.u8.field", &[]),
                "structs with a u8 field",
                "struct 'Name {\n    '_before*,\n    '_field\\: u8,\n    '_after*,\n}",
                Self::STRUCT_TYPE,
            ),
        ]
    }
}
