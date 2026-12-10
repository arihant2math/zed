# rover-toml integration notes

- `CargoTomlPsiPattern` patterns that need the `Cargo.toml` file check return
  `rover_core::lang_core::DbPsiPattern`; `PathPatternType::pattern` therefore returns
  `DbPsiPattern`, and the `Workspace` variant combines its two patterns with a private
  `or_db` helper (`DbPsiPattern` has no `or` combinator upstream).
- `CargoTomlFindUsagesHandlerFactory::can_find_usages` takes `db: &RoverDb` because
  `is_feature_def` needs the database.
- `json_schema/cargo.toml-schema.json` is Rover's own bundled Cargo manifest schema (the upstream
  resource is empty). `CargoTomlKeysCompletionProvider`, `CargoTomlSchemaValuesCompletionProvider`
  and `CargoTomlSchemaInspection` are driven by it through `json_schema::cargo_toml_schema`;
  the example-based `completion::TomlSchema` is kept as a port but no longer used for completion.
  `CargoTomlInvalidValueInspection` keeps reporting `edition`/`resolver` values, and the schema
  inspection skips the values it checks.
