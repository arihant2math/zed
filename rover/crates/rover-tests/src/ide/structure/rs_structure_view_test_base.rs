//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/structure/RsStructureViewTestBase.kt

use std::cell::RefCell;
use std::cmp::Ordering;

use indexmap::IndexMap;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_ide::structure::{
    RsPsiStructureViewFactory, RsStructureViewElement, RsStructureViewModel,
};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::DriverContext;
use rover_test_harness::util::{assert_same_lines, trim_margin};
use rustc_hash::FxHashSet;

/// The structure view of the file open in the editor, IntelliJ's `StructureViewComponent`.
/// No sorter or filter is toggled initially.
pub struct StructureViewComponent<'a> {
    db: &'a RoverDb,
    model: RsStructureViewModel,
    active_actions: RefCell<FxHashSet<String>>,
}

impl<'a> StructureViewComponent<'a> {
    /// `myFixture.testStructureView`: the structure view of the file open in the editor of
    /// `fixture`.
    pub fn new(fixture: &'a TestFixture) -> StructureViewComponent<'a> {
        let db = fixture.db();
        let file = RsFileBase::from_file_id(db, fixture.file_id())
            .expect("the structure view is tested on Rust files");
        let model = RsPsiStructureViewFactory
            .get_structure_view_builder(file)
            .create_structure_view_model(Some(fixture.editor()));
        StructureViewComponent {
            db,
            model,
            active_actions: RefCell::default(),
        }
    }

    /// Toggles the sorter or filter named `name`.
    pub fn set_action_active(&self, name: &str, state: bool) {
        let mut active = self.active_actions.borrow_mut();
        if state {
            active.insert(name.to_owned());
        } else {
            active.remove(name);
        }
    }

    pub fn is_action_active(&self, name: &str) -> bool {
        self.active_actions.borrow().contains(name)
    }

    /// The children of `element` shown in the tree: those passing every active filter, ordered
    /// by the active sorters (and the sorters that cannot be toggled), the first sorter deciding
    /// first.
    fn tree_children(&self, element: &RsStructureViewElement) -> Vec<RsStructureViewElement> {
        if self.model.is_always_leaf(element) {
            return Vec::new();
        }
        let mut children = element.children(self.db);
        for filter in self.model.filters() {
            if self.is_action_active(filter.name()) {
                children.retain(|child| filter.is_visible(self.db, child));
            }
        }
        let sorters = self
            .model
            .sorters()
            .into_iter()
            .filter(|sorter| !sorter.is_visible() || self.is_action_active(sorter.name()))
            .collect::<Vec<_>>();
        if !sorters.is_empty() {
            children.sort_by(|a, b| {
                sorters
                    .iter()
                    .map(|sorter| sorter.compare(self.db, a, b))
                    .find(|ordering| ordering.is_ne())
                    .unwrap_or(Ordering::Equal)
            });
        }
        children
    }

    /// `PlatformTestUtil.expandAll(tree)` followed by `PlatformTestUtil.print(tree, root,
    /// PrintInfo([NAME_KEY], [VISIBILITY_KEY]), false)`.
    pub fn print(&self) -> String {
        let mut lines = Vec::new();
        self.print_node(self.model.root(), 0, &mut lines);
        lines.join("\n")
    }

    fn print_node(&self, element: &RsStructureViewElement, level: usize, lines: &mut Vec<String>) {
        let children = self.tree_children(element);
        let mut line = " ".repeat(level);
        if !children.is_empty() {
            line.push('-');
        }
        line.push_str(&self.to_test_string(element));
        lines.push(line);
        for child in &children {
            self.print_node(child, level + 1, lines);
        }
    }

    /// `Queryable.Util.print(element, printInfo)`: the first recorded value followed by the
    /// values of the info keys.
    fn to_test_string(&self, element: &RsStructureViewElement) -> String {
        let mut info = IndexMap::new();
        element.put_info(self.db, &mut info);
        let id = info.values().next().map_or("null", String::as_str);
        let details = [RsStructureViewElement::VISIBILITY_KEY]
            .iter()
            .filter_map(|key| info.get(*key).map(|value| format!("{key}={value}")))
            .collect::<Vec<_>>()
            .join(",");
        if details.is_empty() {
            id.to_owned()
        } else {
            format!("{id} {details}")
        }
    }
}

/// `assertTreeEqual(tree, expected)`.
#[track_caller]
pub fn assert_tree_equal(component: &StructureViewComponent<'_>, expected: &str) {
    assert_same_lines(expected.trim(), component.print().trim());
}

/// `doTestStructureView(code, fileName, actions)`.
pub fn do_test_structure_view(
    ctx: &DriverContext<'_>,
    code: &str,
    file_name: &str,
    actions: impl Fn(&StructureViewComponent<'_>),
) {
    ctx.base().run(|fixture| {
        fixture.configure_by_text_named(file_name, code);
        actions(&StructureViewComponent::new(fixture));
    });
}

/// `doTestSingleAction(code, expected, fileName, actions)`.
pub fn do_test_single_action(
    ctx: &DriverContext<'_>,
    code: &str,
    expected: &str,
    file_name: &str,
    actions: impl Fn(&StructureViewComponent<'_>),
) {
    let expected = trim_margin(expected);
    do_test_structure_view(ctx, code, file_name, |component| {
        actions(component);
        assert_tree_equal(component, &expected);
    });
}
