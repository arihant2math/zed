# rover-toml integration notes

- `CargoTomlPsiPattern` patterns that need the `Cargo.toml` file check return
  `rover_core::lang_core::DbPsiPattern`; `PathPatternType::pattern` therefore returns
  `DbPsiPattern`, and the `Workspace` variant combines its two patterns with `DbPsiPattern::or`.
- `CargoTomlFindUsagesHandlerFactory::can_find_usages` takes `db: &RoverDb` because
  `is_feature_def` needs the database.
- `json_schema/cargo.toml-schema.json` is Rover's own bundled Cargo manifest schema (the upstream
  resource is empty). `json_schema::cargo_toml_schema` (`CargoTomlSchema`) is the single schema model: it is the home
  of both `TomlSchema.kt` and `CargoTomlJsonSchemaProviderFactory.kt`, and drives
  `CargoTomlKeysCompletionProvider`, `CargoTomlSchemaValuesCompletionProvider` and
  `CargoTomlSchemaInspection`. The example-based Kotlin `TomlSchema` has no separate port.
  `CargoTomlInvalidValueInspection` keeps reporting `edition`/`resolver` values, and the schema
  inspection skips the values it checks.
