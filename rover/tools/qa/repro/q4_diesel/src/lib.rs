// No diagnostics are ever published for this file (none within 600 s of opening it; an empty file in this
// crate gets them within 1 s), and hover/completion in it time out: trait selection for `MigrationHarness<Sqlite>` recurses through diesel's blanket impls
// (`ImplLookup::select_without_confirm` -> `can_evaluate_obligations` -> `FulfillmentContext` ->
// `combine_types`, more than 256 frames deep). The diesel workspace has the same stacks on
// `connection/statement_cache/strategy.rs`, `query_builder/query_id.rs` and others (60 s diagnostics
// timeouts, 30 s completion/hover timeouts).
use diesel::SqliteConnection;
use diesel_migrations::{FileBasedMigrations, MigrationHarness};

pub fn migrate(conn: &mut SqliteConnection, migrations: FileBasedMigrations) {
    conn.run_pending_migrations(migrations).unwrap();
}
