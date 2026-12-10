//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/jsonSchema/CargoTomlJsonSchemaProviderFactory.kt

use rover_base::bundle::RsBundle;
use rover_base::vfs::VirtualFile;
use rover_db::RoverDb;

use crate::json_schema::cargo_toml_schema::CARGO_TOML_SCHEMA_JSON;

/// Where a JSON schema comes from. Embedded schemas have priority over remote ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SchemaType {
    Schema,
    EmbeddedSchema,
    RemoteSchema,
    StandardSchema,
}

pub trait JsonSchemaFileProvider {
    fn is_available(&self, file: &VirtualFile<'_>) -> bool;
    fn name(&self) -> String;
    fn schema_type(&self) -> SchemaType;
    fn is_user_visible(&self) -> bool;
    /// The content of the schema file.
    fn schema_file(&self) -> Option<&'static str>;
}

pub trait JsonSchemaProviderFactory {
    fn providers(&self, db: &RoverDb) -> Vec<Box<dyn JsonSchemaFileProvider>>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlJsonSchemaProviderFactory;

impl JsonSchemaProviderFactory for CargoTomlJsonSchemaProviderFactory {
    fn providers(&self, _db: &RoverDb) -> Vec<Box<dyn JsonSchemaFileProvider>> {
        vec![Box::new(CargoTomlJsonSchemaFileProvider)]
    }
}

/// Provides the bundled JSON schema of `Cargo.toml` files.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlJsonSchemaFileProvider;

impl CargoTomlJsonSchemaFileProvider {
    pub const SCHEMA_PATH: &'static str = "/jsonSchema/cargo.toml-schema.json";
}

impl JsonSchemaFileProvider for CargoTomlJsonSchemaFileProvider {
    fn is_available(&self, file: &VirtualFile<'_>) -> bool {
        file.name() == "Cargo.toml"
    }

    fn name(&self) -> String {
        RsBundle::message("cargo.toml.schema", &[])
    }

    fn schema_type(&self) -> SchemaType {
        SchemaType::EmbeddedSchema
    }

    fn is_user_visible(&self) -> bool {
        false
    }

    fn schema_file(&self) -> Option<&'static str> {
        Some(CARGO_TOML_SCHEMA_JSON)
    }
}
