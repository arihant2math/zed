//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve2/RsMultipleDefMapsUpdateTest.kt

use rover_core::crate_::{CrateGraphServiceExt, CratePersistentId, CrateRef};
use rover_core::resolve2::{DefMapServiceExt, get_all_def_maps};
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

use self::CrateInfo::*;

/// The crates of `WithDependencyRustProjectDescriptor.createTestCargoWorkspace`:
///
/// ```text
/// BIN -> LIB -> DEP_LIB -> TRANS_LIB -> TRANS_LIB2
///                  |
///                  +-----> DEP_LIB2
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum CrateInfo {
    Bin,
    Lib,
    DepLib,
    DepLib2,
    TransLib,
    TransLib2,
}

impl CrateInfo {
    const ALL: [CrateInfo; 6] = [Bin, Lib, DepLib, DepLib2, TransLib, TransLib2];

    fn crate_root_path(self) -> &'static str {
        match self {
            Bin => "main.rs",
            Lib => "lib.rs",
            DepLib => "dep-lib/lib.rs",
            DepLib2 => "dep-lib-new/lib.rs",
            TransLib => "trans-lib/lib.rs",
            TransLib2 => "trans-lib-2/lib.rs",
        }
    }

    fn crate_(self, fixture: &TestFixture) -> CrateRef {
        let path = self.crate_root_path();
        let crate_root = fixture
            .find_file_in_temp_dir(path)
            .unwrap_or_else(|| panic!("{path} exists"));
        fixture
            .db()
            .crate_graph()
            .find_crate_by_root_mod(fixture.db(), crate_root)
            .unwrap_or_else(|| panic!("{path} is a crate root"))
    }

    fn crate_id(self, fixture: &TestFixture) -> CratePersistentId {
        self.crate_(fixture).id().expect("the crate has an id")
    }
}

// Crate roots are empty files.
const CODE_ALL_CRATES: &str = "
//- main.rs
//- lib.rs
//- dep-lib/lib.rs
//- dep-lib-new/lib.rs
//- trans-lib/lib.rs
//- trans-lib-2/lib.rs
";

/// Runs `body` after `setUp`, which creates the crate roots and builds all def maps.
fn run(ctx: &MethodContext<'_>, body: impl Fn(&TestFixture)) {
    ctx.run(|fixture| {
        fixture.create_file_tree(&file_tree_from_text(CODE_ALL_CRATES));
        get_all_def_maps(fixture.db());
        body(fixture);
    });
}

/// Adds a function to the root module of each of `crates`.
fn modify_crates(fixture: &TestFixture, crates: &[CrateInfo]) {
    for &crate_to_modify in crates {
        let db = fixture.db();
        let file = crate_to_modify
            .crate_(fixture)
            .root_mod_file()
            .expect("the crate has a root module");
        let modification_count = db.revisions().rust_structure_tracker().get();
        let mut text = db.file_text(file).as_deref().unwrap_or_default().to_owned();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("pub fn foo{modification_count}() {{}}\n"));
        fixture.write_file(crate_to_modify.crate_root_path(), &text);
    }
}

/// Gets the def map of `crate_info` and checks that exactly the def maps of
/// `crates_updated_expected` were rebuilt for that.
#[track_caller]
fn get_def_map(
    fixture: &TestFixture,
    crate_info: CrateInfo,
    crates_updated_expected: &[CrateInfo],
) {
    let db = fixture.db();
    let service = db.def_map_service();
    let crate_ids: Vec<CratePersistentId> = db
        .crate_graph()
        .top_sorted_crates(db)
        .iter()
        .filter_map(|it| it.id())
        .collect();
    let def_map_stamps = || -> Vec<i64> {
        crate_ids
            .iter()
            .map(|&id| {
                service
                    .get_def_map_holder(id)
                    .def_map()
                    .unwrap_or_else(|| panic!("crate {id:?} has a def map"))
                    .timestamp
            })
            .collect()
    };

    let def_map_stamps_old = def_map_stamps();
    service
        .get_or_update_if_needed(db, crate_info.crate_id(fixture))
        .expect("the crate has a def map");
    let def_map_stamps_new = def_map_stamps();

    let crate_infos: Vec<(CrateInfo, CratePersistentId)> = CrateInfo::ALL
        .iter()
        .map(|&it| (it, it.crate_id(fixture)))
        .collect();
    let mut crates_updated_actual: Vec<CrateInfo> = crate_ids
        .iter()
        .zip(def_map_stamps_old.iter().zip(&def_map_stamps_new))
        .filter(|(_, (old, new))| old != new)
        .map(|(&id, _)| {
            let mut matching = crate_infos.iter().filter(|(_, it)| *it == id);
            let (info, _) = matching
                .next()
                .unwrap_or_else(|| panic!("crate {id:?} is one of the test crates"));
            assert!(matching.next().is_none(), "crate {id:?} is ambiguous");
            *info
        })
        .collect();
    crates_updated_actual.sort();
    let mut crates_updated_expected = crates_updated_expected.to_vec();
    crates_updated_expected.sort();
    assert_eq!(crates_updated_expected, crates_updated_actual);
}

fn test_no_modifications(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        get_def_map(f, Bin, &[]);
        get_def_map(f, Lib, &[]);
    });
}

fn test_modify_binary_crate(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        modify_crates(f, &[Bin]);
        get_def_map(f, Lib, &[]);
        get_def_map(f, Bin, &[Bin]);
        get_def_map(f, Bin, &[]);

        modify_crates(f, &[Bin]);
        get_def_map(f, Lib, &[]);
        get_def_map(f, Bin, &[Bin]);
    });
}

fn test_modify_trans_lib_and_trans_lib_2_crates(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        modify_crates(f, &[TransLib2]);
        get_def_map(f, DepLib, &[DepLib, TransLib, TransLib2]);
        modify_crates(f, &[TransLib]);
        get_def_map(f, Lib, &[Lib, DepLib, TransLib]);
    });
}

fn test_modify_trans_lib_2_crate_1(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        modify_crates(f, &[TransLib2]);
        get_def_map(f, TransLib2, &[TransLib2]);
        get_def_map(f, TransLib, &[TransLib]);
        get_def_map(f, DepLib, &[DepLib]);
        get_def_map(f, Lib, &[Lib]);
        get_def_map(f, Bin, &[Bin]);
    });
}

fn test_modify_trans_lib_2_crate_2(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        modify_crates(f, &[TransLib2]);
        get_def_map(f, TransLib, &[TransLib, TransLib2]);
        get_def_map(f, Bin, &[Bin, Lib, DepLib]);
    });
}

fn test_modify_dep_lib_2_and_trans_lib_2_crates_1(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        modify_crates(f, &[DepLib2, TransLib2]);
        get_def_map(f, DepLib, &[DepLib, DepLib2, TransLib, TransLib2]);
        get_def_map(f, DepLib, &[]);
    });
}

fn test_modify_dep_lib_2_and_trans_lib_2_crates_2(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        modify_crates(f, &[DepLib2, TransLib2]);
        get_def_map(f, DepLib2, &[DepLib2]);
        get_def_map(f, TransLib, &[TransLib, TransLib2]);
        get_def_map(f, DepLib, &[DepLib]);
        get_def_map(f, DepLib, &[]);
    });
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsMultipleDefMapsUpdateTest",
        [
            test_no_modifications,
            test_modify_binary_crate,
            test_modify_trans_lib_and_trans_lib_2_crates,
            test_modify_trans_lib_2_crate_1,
            test_modify_trans_lib_2_crate_2,
            test_modify_dep_lib_2_and_trans_lib_2_crates_1,
            test_modify_dep_lib_2_and_trans_lib_2_crates_2
        ]
    );
}
