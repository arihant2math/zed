//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/structure/RsNavBarTest.kt

use rover_base::vfs::VfsPath;
use rover_core::psi::element::{AnyRsElement, PsiElement};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_ide::structure::{RsNavBarModelExtension, RsStructureViewElement};
use rover_syntax::ptr::NodeKey;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::markers::{extract_carets, has_caret_marker};

/// An item of the navigation bar.
enum NavBarItem {
    Directory(VfsPath),
    Element(AnyRsElement),
}

/// `NavBarModel.updateModel(editor.dataContext)`: the items from the content root of the open
/// file down to the element at the caret, outermost first.
fn nav_bar_model(fixture: &TestFixture) -> Vec<NavBarItem> {
    let db = fixture.db();
    let file = RsFileBase::from_file_id(db, fixture.file_id()).expect("main.rs is a Rust file");
    let leaf = RsNavBarModelExtension
        .get_leaf_element(db, &file, fixture.editor())
        .unwrap_or_else(|| file_element(&file));
    let content_root = fixture.project_dir();
    let mut model = vec![NavBarItem::Element(leaf)];
    loop {
        let parent = match model.last().expect("the model starts with the leaf") {
            NavBarItem::Element(element) => match parent_in_structure(db, element) {
                Some(parent) => NavBarItem::Element(parent),
                None => default_parent(db, element),
            },
            NavBarItem::Directory(dir) if dir == content_root => break,
            NavBarItem::Directory(dir) => match dir.parent() {
                Some(parent) => NavBarItem::Directory(parent),
                None => break,
            },
        };
        model.push(parent);
    }
    model.reverse();
    model
}

fn file_element(file: &RsFileBase) -> AnyRsElement {
    match file {
        RsFileBase::File(file) => file.clone().into(),
        RsFileBase::CodeFragment(fragment) => fragment.clone().into(),
    }
}

/// `StructureAwareNavBarModelExtension.getParent`: the node of the structure view of the file
/// of `element` having it as a child.
fn parent_in_structure(db: &RoverDb, element: &AnyRsElement) -> Option<AnyRsElement> {
    let file = element.containing_file(db)?;
    let model = RsNavBarModelExtension.create_model(&file, None)?;
    find_parent_in_model(db, model.root(), element.node_key())
}

fn find_parent_in_model(
    db: &RoverDb,
    root: &RsStructureViewElement,
    element: NodeKey,
) -> Option<AnyRsElement> {
    root.children(db).iter().find_map(|child| {
        if child.value().node_key() == element {
            Some(root.value().clone())
        } else {
            find_parent_in_model(db, child, element)
        }
    })
}

/// `DefaultNavBarExtension.getParent`: the directory of a file, the file of other elements.
fn default_parent(db: &RoverDb, element: &AnyRsElement) -> NavBarItem {
    if let AnyRsElement::File(_) = element {
        let path = element
            .psi()
            .file_id()
            .and_then(|file_id| db.file_path(file_id))
            .expect("main.rs has a path");
        return NavBarItem::Directory(path.parent().expect("main.rs is in a directory"));
    }
    let file = element
        .containing_file(db)
        .expect("nav bar elements are in files");
    NavBarItem::Element(file_element(&file))
}

/// `NavBarPresentation.calcPresentableText(item, false)`.
fn presentable_text(db: &RoverDb, item: &NavBarItem) -> String {
    match item {
        NavBarItem::Directory(dir) => dir.name().to_owned(),
        NavBarItem::Element(element) => RsNavBarModelExtension
            .get_presentable_text(db, element)
            .unwrap_or_else(|| element.text(db)),
    }
}

/// `doTest(code, *items)`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let items = (1..ctx.call.positional().len())
        .map(|index| ctx.call.string(index))
        .collect::<Result<Vec<_>, _>>()?;
    ctx.base().run(|fixture| {
        assert!(
            has_caret_marker(code),
            "Please, add `/*caret*/` or `<caret>` marker to\n{code}"
        );
        let mut configured = String::new();
        fixture.inline_file_with(code, "main.rs", |code| {
            configured = code.to_owned();
            configured.clone()
        });
        // The caret of the editor is the primary one: the last of several carets.
        if let Some(offset) = extract_carets(&configured)
            .carets
            .last()
            .and_then(|caret| caret.offset())
        {
            fixture.editor_mut().move_caret_to_offset(offset);
        }
        let db = fixture.db().clone();
        let actual: Vec<String> = nav_bar_model(fixture)
            .iter()
            .map(|item| presentable_text(&db, item))
            .collect();
        let mut expected = vec!["src".to_owned(), "main.rs".to_owned()];
        expected.extend(items.iter().map(|it| (*it).to_owned()));
        assert_eq!(expected, actual);
    });
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsNavBarTest", "doTest", do_test_driver);
}
