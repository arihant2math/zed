# rover-toml integration notes

- `CargoTomlPsiPattern` patterns that need the `Cargo.toml` file check return
  `rover_core::lang_core::DbPsiPattern`; `PathPatternType::pattern` therefore returns
  `DbPsiPattern`, and the `Workspace` variant combines its two patterns with a private
  `or_db` helper (`DbPsiPattern` has no `or` combinator upstream).
- `CargoTomlFindUsagesHandlerFactory::can_find_usages` takes `db: &RoverDb` because
  `is_feature_def` needs the database.
