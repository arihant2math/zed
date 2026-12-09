//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve2/TestAllStdlibFilesAreIndexed.kt

use rover_core::crate_::crate_graph_service::CrateGraphServiceExt;
use rover_core::resolve2::def_map_service::DefMapServiceExt;
use rover_db::index::SourceRootKind;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "TestAllStdlibFilesAreIndexed",
        [test_all_stdlib_files_are_indexed]
    );
}

fn test_all_stdlib_files_are_indexed(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        fixture.inline_main("");
        let db = fixture.db();
        let crate_ids: Vec<_> = db
            .crate_graph()
            .top_sorted_crates(db)
            .iter()
            .filter_map(|it| it.id())
            .collect();
        let def_maps = db
            .def_map_service()
            .get_or_update_if_needed_list(db, &crate_ids);
        let mut used_files: Vec<_> = def_maps
            .values()
            .flatten()
            .flat_map(|it| it.file_infos.read().keys().copied().collect::<Vec<_>>())
            .collect();
        used_files.sort_unstable();
        used_files.dedup();
        // `shouldIndexFile`: the file is in the content or in a library of the project.
        let not_indexed_files: Vec<String> = used_files
            .into_iter()
            .filter(|&file| {
                !matches!(
                    db.source_root(file),
                    SourceRootKind::Workspace | SourceRootKind::Library
                )
            })
            .map(|file| {
                db.file_path(file)
                    .map_or_else(|| format!("{file:?}"), |it| it.to_string())
            })
            .collect();
        if !not_indexed_files.is_empty() {
            let file_paths = not_indexed_files
                .iter()
                .map(|it| format!("  {it}"))
                .collect::<Vec<_>>()
                .join("\n");
            panic!(
                "The following files are not indexed but are included to the module tree.\n\
                 If the files are parts of stdlib, they must be added to `additionalRoots()`.\n\
                 Files:\n{file_paths}"
            );
        }
    });
}
