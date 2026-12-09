//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/RsMacroExpansionCachingToolchainTest.kt

use camino::Utf8PathBuf;
use indexmap::IndexMap;
use rover_base::vfs::VfsPath;
use rover_core::macros::macro_expansion_file_system::MacroExpansionFileSystem;
use rover_core::macros::macro_expansion_manager::{
    MacroExpansionScope, MacroExpansionUnitTestDisposable, get_base_macro_dir,
    macro_expansion_manager,
};
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::rs_macro_call::RsMacroCallExt;
use rover_core::psi::ext::rs_possible_macro_call::RsPossibleMacroCallExt;
use rover_core::psi::rs_file::RsFile;
use rover_syntax::generated::nodes::RsMacroCall;
use rover_test_harness::file_tree::{file_tree, file_tree_from_text};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;
use rover_test_harness::toolchain::{RsWithToolchainTestBase, ToolchainFixture, new_temp_dir};

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsMacroExpansionCachingToolchainTest",
        [
            test_re_open_project_without_changes,
            test_touch_definition_at_separate_file,
            test_touch_usage_at_separate_file,
            test_edit_usage_at_same_file,
            test_edit_usage_at_separate_file,
            test_edit_definition_at_same_file,
            test_edit_definition_at_separate_file,
        ]
    );
}

/// A change of the project files made while the project is closed.
type Action = Box<dyn Fn(&Utf8PathBuf)>;

fn do_nothing() -> Action {
    Box::new(|_| {})
}

fn touch_file(path: &'static str) -> Action {
    Box::new(move |root| {
        let path = root.join(path);
        let text = read(&path);
        write(&path, &format!("{text} "));
    })
}

fn replace_in_file(path: &'static str, find: &'static str, replace: &'static str) -> Action {
    Box::new(move |root| {
        let path = root.join(path);
        let text = read(&path);
        write(&path, &text.replace(find, replace));
    })
}

#[track_caller]
fn read(path: &Utf8PathBuf) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("cannot read {path}: {error}"))
}

#[track_caller]
fn write(path: &Utf8PathBuf, text: &str) {
    std::fs::write(path, text).unwrap_or_else(|error| panic!("cannot write {path}: {error}"));
}

/// Removes the expansion storage of the test from the macro expansion directory.
struct ExpansionStorageCleanup(String);

impl Drop for ExpansionStorageCleanup {
    fn drop(&mut self) {
        if let Some(dir) = get_base_macro_dir() {
            let _ = std::fs::remove_file(dir.join(format!("{}.dat", self.0)));
        }
    }
}

/// `checkReExpanded(action, code, names)`: expands the macros of the project, closes it
/// (saving the expansions), applies `action` to its files and opens it again. Exactly the
/// macros `names` must be expanded anew.
fn check_re_expanded(ctx: &MethodContext<'_>, action: Action, code: &str, names: &[&str]) {
    let base = RsWithToolchainTestBase::new(ctx.base());
    if let Some(reason) = base.skip_test_reason() {
        eprintln!("SKIP \"{}\": {reason}", ctx.method.name);
        return;
    }
    let (dir, root) = new_temp_dir();
    let local_root = Utf8PathBuf::from(root.as_str());
    let cache_directory = format!(
        "mocked-{}",
        dir.path()
            .file_name()
            .and_then(|it| it.to_str())
            .expect("a temporary directory has a name")
    );
    let _cleanup = ExpansionStorageCleanup(cache_directory.clone());
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [package]
                name = "hello"
                version = "0.1.0"
                authors = []
            "#,
        );
        b.dir_tree("src", file_tree_from_text(code));
    });

    let old_stamps = {
        let mut f = base.set_up();
        f.create_in(&tree, &root);
        let disposable =
            attach_cargo_project_and_expand_macros(&mut f, &root, &cache_directory, false);
        let stamps = collect_stamps(&f, &root);
        disposable.dispose(f.db());
        stamps
    };

    action(&local_root);

    let mut f = base.set_up();
    let disposable = attach_cargo_project_and_expand_macros(&mut f, &root, &cache_directory, true);
    let new_stamps = collect_stamps(&f, &root);
    disposable.dispose(f.db());
    let changed: Vec<&str> = new_stamps
        .iter()
        .filter(|(name, stamp)| old_stamps.get(*name) != Some(stamp))
        .map(|(name, _)| name.as_str())
        .collect();
    assert!(
        changed == names,
        "Expected to re-expand {names:?}, re-expanded {changed:?} instead"
    );
}

/// `setUnitTestExpansionModeAndDirectory(WORKSPACE, cacheDirectory, clearCacheBeforeDispose)`
/// followed by `attachCargoProject` of the project at `root`, with `root` as a content root
/// (`tuneFixture`).
fn attach_cargo_project_and_expand_macros(
    f: &mut ToolchainFixture,
    root: &VfsPath,
    cache_directory: &str,
    clear_cache_before_dispose: bool,
) -> MacroExpansionUnitTestDisposable {
    f.fixture()
        .cargo_projects()
        .set_content_roots(vec![f.cargo_project_directory().clone(), root.clone()]);
    let disposable = macro_expansion_manager(f.db()).set_unit_test_expansion_mode_and_directory(
        f.db(),
        MacroExpansionScope::Workspace,
        cache_directory,
        clear_cache_before_dispose,
    );
    let manifest = Utf8PathBuf::from(root.join("Cargo.toml").as_str());
    assert!(f.cargo_projects().attach_cargo_project(&manifest));
    f.update_macro_expansions();
    f.open_path_in_editor(&root.join("src/main.rs"));
    disposable
}

/// The time stamps of the expansion files of the macro calls of `src/main.rs` by the names of
/// the called macros, `myFixture.file.childrenOfType<RsMacroCall>().collectStamps()`.
#[track_caller]
fn collect_stamps(f: &ToolchainFixture, root: &VfsPath) -> IndexMap<String, u64> {
    let db = f.db();
    let main = f
        .vfs()
        .find_file(&root.join("src/main.rs"))
        .expect("src/main.rs exists")
        .file_id();
    let file = RsFile::from_file_id(db, main).expect("src/main.rs is a Rust file");
    let fs = MacroExpansionFileSystem::get_instance(db);
    file.psi_node()
        .children_of_type::<PsiNode<RsMacroCall>>(db)
        .into_iter()
        .map(|call| {
            let name = call.macro_name(db).to_string();
            let expansion = call
                .expansion(db)
                .unwrap_or_else(|| panic!("failed to expand macro {name}!"));
            let path = expansion
                .file
                .path(db)
                .unwrap_or_else(|| panic!("the expansion of {name} is not stored in a file"));
            let time_stamp = fs
                .timestamp(path.as_str())
                .unwrap_or_else(|| panic!("the expansion file of {name} does not exist"));
            (name, time_stamp)
        })
        .collect()
}

fn test_re_open_project_without_changes(ctx: &MethodContext<'_>) {
    check_re_expanded(
        ctx,
        do_nothing(),
        r#"
        //- main.rs
        macro_rules! foo { ($ i:ident) => { mod $ i {} } }
        macro_rules! bar { ($ i:ident) => { mod $ i {} } }
        foo!(a);
        bar!(a);
    "#,
        &[],
    );
}

fn test_touch_definition_at_separate_file(ctx: &MethodContext<'_>) {
    check_re_expanded(
        ctx,
        touch_file("src/foo.rs"),
        r#"
        //- foo.rs
        macro_rules! foo { ($ i:ident) => { mod $ i {} } }
        //- bar.rs
        macro_rules! bar { ($ i:ident) => { mod $ i {} } }
        //- main.rs
        #[macro_use]
        mod foo;
        #[macro_use]
        mod bar;
        foo!(a);
        bar!(a);
    "#,
        &[],
    );
}

fn test_touch_usage_at_separate_file(ctx: &MethodContext<'_>) {
    check_re_expanded(
        ctx,
        touch_file("src/main.rs"),
        r#"
        //- def.rs
        macro_rules! foo { ($ i:ident) => { mod $ i {} } }
        //- main.rs
        #[macro_use]
        mod def;
        foo!(a);
    "#,
        &[],
    );
}

fn test_edit_usage_at_same_file(ctx: &MethodContext<'_>) {
    check_re_expanded(
        ctx,
        replace_in_file("src/main.rs", "aaa", "aab"),
        r#"
        //- main.rs
        macro_rules! foo { ($ i:ident) => { mod $ i {} } }
        foo!(aaa);
    "#,
        &["foo"],
    );
}

fn test_edit_usage_at_separate_file(ctx: &MethodContext<'_>) {
    check_re_expanded(
        ctx,
        replace_in_file("src/main.rs", "aaa", "aab"),
        r#"
        //- def.rs
        macro_rules! foo { ($ i:ident) => { mod $ i {} } }
        //- main.rs
        #[macro_use]
        mod def;
        foo!(aaa);
    "#,
        &["foo"],
    );
}

fn test_edit_definition_at_same_file(ctx: &MethodContext<'_>) {
    check_re_expanded(
        ctx,
        replace_in_file("src/main.rs", "aaa", "aab"),
        r#"
        //- main.rs
        macro_rules! foo { ($ i:ident) => { fn $ i() { aaa; } } }
        foo!(a);
    "#,
        &["foo"],
    );
}

fn test_edit_definition_at_separate_file(ctx: &MethodContext<'_>) {
    check_re_expanded(
        ctx,
        replace_in_file("src/def.rs", "aaa", "aab"),
        r#"
        //- def.rs
        macro_rules! foo { ($ i:ident) => { fn $ i() { aaa; } } }
        //- main.rs
        #[macro_use]
        mod def;
        foo!(a);
    "#,
        &["foo"],
    );
}
