//! Move Module Items modal.
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/RsMoveTopLevelItemsDialog.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/RsMoveMemberSelection.kt

use std::ops::Range;

use collections::HashSet;
use editor::{Editor, EditorEvent, SelectionEffects};
use gpui::{
    App, DismissEvent, ElementId, Entity, EventEmitter, FocusHandle, Focusable, PathPromptOptions,
    Subscription, Task, Window,
};
use multi_buffer::MultiBufferOffset;
use ui::{
    Banner, Checkbox, Disclosure, Modal, ModalFooter, ModalHeader, Section, Severity, ToggleState,
    Tooltip, prelude::*,
};
use workspace::{ModalView, Workspace};

use super::change_signature_modal::{
    ApplyOutcome, labeled, render_conflicts, render_input, single_line_editor,
};
use crate::{
    RoverClient,
    protocol::{
        self, IconKind, MoveItemNode, MoveItemsData, MoveItemsInput, RefactoringApplyParams,
        RefactoringUserInput,
    },
};

/// The byte range of the file name without its `.rs` extension, selected initially so that a
/// sibling module name can be typed right away.
pub fn stem_selection(path: &str) -> Range<usize> {
    let start = path.rfind(['/', '\\']).map_or(0, |ix| ix + 1);
    let end = path.strip_suffix(".rs").map_or(path.len(), str::len);
    start..end.max(start)
}

/// Whether moving the selected items from `source_path` into `target_path` can be attempted.
pub fn is_valid_target(source_path: &str, target_path: &str, selected_items: usize) -> bool {
    target_path != source_path && target_path.ends_with(".rs") && selected_items > 0
}

pub(crate) fn icon_for_kind(kind: IconKind) -> Option<IconName> {
    Some(match kind {
        IconKind::Rust | IconKind::RustFile | IconKind::MainRs | IconKind::ModRs => {
            IconName::FileRust
        }
        IconKind::Crate | IconKind::Module => IconName::Folder,
        IconKind::Struct | IconKind::Union | IconKind::Enum | IconKind::EnumVariant => {
            IconName::Box
        }
        IconKind::Trait | IconKind::Impl | IconKind::Implemented => IconName::Blocks,
        IconKind::Function
        | IconKind::Method
        | IconKind::ImplementingMethod
        | IconKind::OverridingMethod
        | IconKind::RecursiveCall => IconName::Code,
        IconKind::Macro
        | IconKind::Macro2
        | IconKind::ProcMacro
        | IconKind::Attribute
        | IconKind::MacroExpansion => IconName::Hash,
        IconKind::TypeAlias
        | IconKind::Constant
        | IconKind::MutStatic
        | IconKind::StaticMark
        | IconKind::Field
        | IconKind::MutArgument
        | IconKind::MutBinding => IconName::SquareDot,
        _ => return None,
    })
}

/// A scrollable list of the problems reported by `rover/refactoring/apply`.
pub(crate) fn render_conflict_list(
    id: impl Into<ElementId>,
    conflicts: &[String],
) -> impl IntoElement {
    div()
        .id(id.into())
        .max_h(rems(20.))
        .overflow_y_scroll()
        .child(render_conflicts(conflicts))
}

/// A row of the item tree as currently displayed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisibleRow<'a> {
    pub node: &'a MoveItemNode,
    pub depth: usize,
    pub state: ToggleState,
    pub expanded: bool,
}

fn is_group(node: &MoveItemNode) -> bool {
    !node.children.is_empty()
}

fn collect_leaves<'a>(node: &'a MoveItemNode, leaves: &mut Vec<&'a MoveItemNode>) {
    if is_group(node) {
        for child in &node.children {
            collect_leaves(child, leaves);
        }
    } else {
        leaves.push(node);
    }
}

fn find_node(nodes: &[MoveItemNode], id: u32) -> Option<&MoveItemNode> {
    nodes.iter().find_map(|node| {
        if node.id == id {
            Some(node)
        } else {
            find_node(&node.children, id)
        }
    })
}

/// The items of the source module, with structs, enums, traits and type aliases grouped
/// together with their impls under helper nodes. Only leaves are moved; the state of a helper
/// node is derived from its leaves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveItemTree {
    roots: Vec<MoveItemNode>,
    selected: HashSet<u32>,
    expanded: HashSet<u32>,
}

impl MoveItemTree {
    pub fn new(roots: Vec<MoveItemNode>) -> Self {
        let mut leaves = Vec::new();
        for node in &roots {
            collect_initially_selected(node, false, &mut leaves);
        }
        let selected = leaves.into_iter().collect();
        Self {
            roots,
            selected,
            expanded: HashSet::default(),
        }
    }

    pub fn roots(&self) -> &[MoveItemNode] {
        &self.roots
    }

    fn leaves(&self, node: &MoveItemNode) -> Vec<u32> {
        let mut leaves = Vec::new();
        collect_leaves(node, &mut leaves);
        leaves.into_iter().map(|leaf| leaf.id).collect()
    }

    fn node_state(&self, node: &MoveItemNode) -> ToggleState {
        let leaves = self.leaves(node);
        let selected = leaves
            .iter()
            .filter(|id| self.selected.contains(id))
            .count();
        if selected == 0 {
            ToggleState::Unselected
        } else if selected == leaves.len() {
            ToggleState::Selected
        } else {
            ToggleState::Indeterminate
        }
    }

    pub fn state(&self, id: u32) -> Option<ToggleState> {
        find_node(&self.roots, id).map(|node| self.node_state(node))
    }

    /// Includes or excludes the node and, for helper nodes, all of their leaves. Returns whether
    /// the selection changed.
    pub fn set_included(&mut self, id: u32, included: bool) -> bool {
        let Some(node) = find_node(&self.roots, id) else {
            return false;
        };
        let mut changed = false;
        for leaf in self.leaves(node) {
            changed |= if included {
                self.selected.insert(leaf)
            } else {
                self.selected.remove(&leaf)
            };
        }
        changed
    }

    pub fn is_expanded(&self, id: u32) -> bool {
        self.expanded.contains(&id)
    }

    pub fn toggle_expanded(&mut self, id: u32) {
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
    }

    pub fn visible_rows(&self) -> Vec<VisibleRow<'_>> {
        let mut rows = Vec::new();
        for node in &self.roots {
            self.push_visible_rows(node, 0, &mut rows);
        }
        rows
    }

    fn push_visible_rows<'a>(
        &'a self,
        node: &'a MoveItemNode,
        depth: usize,
        rows: &mut Vec<VisibleRow<'a>>,
    ) {
        let expanded = self.is_expanded(node.id);
        rows.push(VisibleRow {
            node,
            depth,
            state: self.node_state(node),
            expanded,
        });
        if expanded {
            for child in &node.children {
                self.push_visible_rows(child, depth + 1, rows);
            }
        }
    }

    /// The ids of the included leaves, in tree order.
    pub fn selected_ids(&self) -> Vec<u32> {
        let mut leaves = Vec::new();
        for node in &self.roots {
            collect_leaves(node, &mut leaves);
        }
        leaves
            .into_iter()
            .map(|leaf| leaf.id)
            .filter(|id| self.selected.contains(id))
            .collect()
    }
}

fn collect_initially_selected(node: &MoveItemNode, parent_selected: bool, ids: &mut Vec<u32>) {
    let selected = parent_selected || node.selected;
    if is_group(node) {
        for child in &node.children {
            collect_initially_selected(child, selected, ids);
        }
    } else if selected {
        ids.push(node.id);
    }
}

/// The move as edited in the modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveItemsForm {
    pub source_file_path: String,
    pub target_path: String,
    pub tree: MoveItemTree,
    pub search_for_references: bool,
}

impl MoveItemsForm {
    pub fn new(data: &MoveItemsData) -> Self {
        Self {
            source_file_path: data.source_file_path.clone(),
            target_path: data.suggested_target_path.clone(),
            tree: MoveItemTree::new(data.nodes.clone()),
            search_for_references: true,
        }
    }

    pub fn can_submit(&self) -> bool {
        is_valid_target(
            &self.source_file_path,
            self.target_path.trim(),
            self.tree.selected_ids().len(),
        )
    }

    pub fn input(&self) -> MoveItemsInput {
        MoveItemsInput {
            target_path: self.target_path.trim().to_string(),
            selected: self.tree.selected_ids(),
            search_for_references: self.search_for_references,
        }
    }

    pub fn apply_params(
        &self,
        session_id: &str,
        force_ignore_conflicts: bool,
    ) -> RefactoringApplyParams {
        RefactoringApplyParams {
            session_id: session_id.to_string(),
            input: RefactoringUserInput::MoveItems(self.input()),
            force_ignore_conflicts,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Editing,
    Conflicts(Vec<String>),
}

/// Asks where the selected top-level items of a module should be moved to.
pub struct MoveTopLevelItemsModal {
    client: RoverClient,
    session_id: String,
    form: MoveItemsForm,
    source_editor: Entity<Editor>,
    target_editor: Entity<Editor>,
    stage: Stage,
    apply_error: Option<String>,
    focus_handle: FocusHandle,
    apply_task: Option<Task<()>>,
    browse_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl MoveTopLevelItemsModal {
    pub fn toggle(
        workspace: &mut Workspace,
        client: RoverClient,
        session_id: String,
        data: MoveItemsData,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        workspace.toggle_modal(window, cx, |window, cx| {
            Self::new(client, session_id, data, window, cx)
        });
    }

    pub fn new(
        client: RoverClient,
        session_id: String,
        data: MoveItemsData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = MoveItemsForm::new(&data);
        let source_editor = single_line_editor(&form.source_file_path, window, cx);
        source_editor.update(cx, |editor, _| editor.set_read_only(true));

        let target_editor = single_line_editor(&form.target_path, window, cx);
        let selection = stem_selection(&form.target_path);
        target_editor.update(cx, |editor, cx| {
            editor.change_selections(SelectionEffects::no_scroll(), window, cx, |selections| {
                selections.select_ranges([
                    MultiBufferOffset(selection.start)..MultiBufferOffset(selection.end)
                ])
            });
        });
        let subscriptions = vec![cx.subscribe(&target_editor, |this, editor, event, cx| {
            if matches!(event, EditorEvent::BufferEdited) {
                this.form.target_path = editor.read(cx).text(cx);
                this.apply_error = None;
                cx.notify();
            }
        })];

        Self {
            client,
            session_id,
            form,
            source_editor,
            target_editor,
            stage: Stage::Editing,
            apply_error: None,
            focus_handle: cx.focus_handle(),
            apply_task: None,
            browse_task: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn form(&self) -> &MoveItemsForm {
        &self.form
    }

    fn set_included(&mut self, id: u32, included: bool, cx: &mut Context<Self>) {
        if self.form.tree.set_included(id, included) {
            self.apply_error = None;
            cx.notify();
        }
    }

    fn toggle_expanded(&mut self, id: u32, cx: &mut Context<Self>) {
        self.form.tree.toggle_expanded(id);
        cx.notify();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.browse_task.is_some() {
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose Destination File".into()),
        });
        self.browse_task = Some(cx.spawn_in(window, async move |this, cx| {
            let path = paths
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|mut paths| paths.pop());
            this.update_in(cx, |this, window, cx| {
                this.browse_task = None;
                if let Some(path) = path {
                    let path = path.to_string_lossy().into_owned();
                    this.target_editor
                        .update(cx, |editor, cx| editor.set_text(path, window, cx));
                }
                window.focus(&this.target_editor.focus_handle(cx), cx);
            })
            .ok();
        }));
    }

    fn apply(&mut self, force_ignore_conflicts: bool, cx: &mut Context<Self>) {
        if self.apply_task.is_some() {
            return;
        }
        let request = self.client.request::<protocol::RefactoringApply>(
            self.form
                .apply_params(&self.session_id, force_ignore_conflicts),
            cx,
        );
        self.apply_task = Some(cx.spawn(async move |this, cx| {
            let outcome = ApplyOutcome::new(request.await);
            this.update(cx, |this, cx| {
                this.apply_task = None;
                match outcome {
                    ApplyOutcome::Applied => cx.emit(DismissEvent),
                    ApplyOutcome::Conflicts(conflicts) => this.stage = Stage::Conflicts(conflicts),
                    ApplyOutcome::Failed(error) => {
                        this.stage = Stage::Editing;
                        this.apply_error = Some(error);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn confirm(&mut self, _: &menu::Confirm, window: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Editing => {
                if self.form.can_submit() {
                    self.apply(false, cx);
                }
            }
            Stage::Conflicts(_) => {
                self.stage = Stage::Editing;
                window.focus(&self.target_editor.focus_handle(cx), cx);
                self.apply(true, cx);
            }
        }
    }

    fn cancel(&mut self, _: &menu::Cancel, window: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Editing => cx.emit(DismissEvent),
            Stage::Conflicts(_) => {
                self.stage = Stage::Editing;
                window.focus(&self.target_editor.focus_handle(cx), cx);
                cx.notify();
            }
        }
    }

    fn cancel_editor(
        &mut self,
        _: &editor::actions::Cancel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel(&menu::Cancel, window, cx);
    }

    fn render_target(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_local = self.client.project().read(cx).is_local();
        h_flex()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .child(render_input(&self.target_editor, true, cx)),
            )
            .when(is_local, |this| {
                this.child(
                    IconButton::new("move-items-browse", IconName::Folder)
                        .tooltip(Tooltip::text("Choose Destination File"))
                        .disabled(self.browse_task.is_some())
                        .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                )
            })
    }

    fn render_tree(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.form.tree.visible_rows().into_iter().map(|row| {
            let id = row.node.id;
            let disclosure = if is_group(row.node) {
                Disclosure::new(("move-items-disclosure", id as usize), row.expanded)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_expanded(id, cx)))
                    .into_any_element()
            } else {
                div().w(rems(1.)).into_any_element()
            };
            h_flex()
                .id(("move-items-row", id as usize))
                .gap_1()
                .py_0p5()
                .pl(rems(1.25 * row.depth as f32))
                .child(disclosure)
                .child(
                    Checkbox::new(("move-items-checkbox", id as usize), row.state).on_click(
                        cx.listener(move |this, state: &ToggleState, _, cx| {
                            this.set_included(id, state.selected(), cx)
                        }),
                    ),
                )
                .children(
                    row.node
                        .icon_kind
                        .and_then(icon_for_kind)
                        .map(|icon| Icon::new(icon).size(IconSize::Small).color(Color::Muted)),
                )
                .child(Label::new(row.node.label.clone()).size(LabelSize::Small))
        });

        v_flex()
            .id("move-items-tree")
            .p_1()
            .max_h(rems(20.))
            .min_h(rems(8.))
            .overflow_y_scroll()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().colors().border_variant)
            .children(rows)
            .when(self.form.tree.roots().is_empty(), |this| {
                this.child(
                    div().p_2().child(
                        Label::new("No items to move")
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    ),
                )
            })
    }

    fn render_editing(&self, cx: &mut Context<Self>) -> Section {
        Section::new().child(
            v_flex()
                .gap_3()
                .child(labeled(
                    "From:",
                    render_input(&self.source_editor, false, cx),
                ))
                .child(labeled("To:", self.render_target(cx)))
                .child(labeled("Items to move", self.render_tree(cx)))
                .child(
                    Checkbox::new(
                        "move-items-search-for-references",
                        ToggleState::from(self.form.search_for_references),
                    )
                    .label("Search for references")
                    .on_click(cx.listener(
                        |this, state: &ToggleState, _, cx| {
                            this.form.search_for_references = state.selected();
                            cx.notify();
                        },
                    )),
                )
                .children(self.apply_error.as_ref().map(|error| {
                    Banner::new()
                        .severity(Severity::Error)
                        .wrap_content(true)
                        .child(Label::new(error.clone()).size(LabelSize::Small))
                })),
        )
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> ModalFooter {
        let (cancel_id, confirm_id, confirm_label, confirm_disabled) = match self.stage {
            Stage::Editing => (
                "move-items-cancel",
                "move-items-refactor",
                "Refactor",
                !self.form.can_submit(),
            ),
            Stage::Conflicts(_) => (
                "move-items-conflicts-cancel",
                "move-items-conflicts-continue",
                "Continue Anyway",
                false,
            ),
        };
        ModalFooter::new().end_slot(
            h_flex()
                .gap_1()
                .child(Button::new(cancel_id, "Cancel").on_click(
                    cx.listener(|this, _, window, cx| this.cancel(&menu::Cancel, window, cx)),
                ))
                .child(
                    Button::new(confirm_id, confirm_label)
                        .style(ButtonStyle::Filled)
                        .disabled(confirm_disabled || self.apply_task.is_some())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.confirm(&menu::Confirm, window, cx)
                        })),
                ),
        )
    }
}

impl EventEmitter<DismissEvent> for MoveTopLevelItemsModal {}
impl ModalView for MoveTopLevelItemsModal {}

impl Focusable for MoveTopLevelItemsModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.stage {
            Stage::Editing => self.target_editor.focus_handle(cx),
            Stage::Conflicts(_) => self.focus_handle.clone(),
        }
    }
}

impl Render for MoveTopLevelItemsModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (headline, section) = match &self.stage {
            Stage::Editing => ("Move Module Items", self.render_editing(cx)),
            Stage::Conflicts(conflicts) => {
                if !self.focus_handle.contains_focused(window, cx) {
                    window.focus(&self.focus_handle, cx);
                }
                (
                    "Problems Detected",
                    Section::new().child(render_conflict_list("move-items-conflicts", conflicts)),
                )
            }
        };
        v_flex()
            .key_context("MoveTopLevelItemsModal")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::cancel_editor))
            .elevation_3(cx)
            .w(rems(40.))
            .child(
                Modal::new("move-items", None)
                    .header(ModalHeader::new().headline(headline))
                    .section(section)
                    .footer(self.render_footer(cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn leaf(id: u32, label: &str, selected: bool) -> MoveItemNode {
        MoveItemNode {
            id,
            label: label.into(),
            kind: "item".into(),
            icon_kind: None,
            is_helper_group: false,
            selected,
            children: Vec::new(),
        }
    }

    fn group(id: u32, label: &str, children: Vec<MoveItemNode>) -> MoveItemNode {
        MoveItemNode {
            id,
            label: label.into(),
            kind: "group".into(),
            icon_kind: None,
            is_helper_group: true,
            selected: false,
            children,
        }
    }

    fn data() -> MoveItemsData {
        MoveItemsData {
            source_file_path: "/project/src/foo.rs".into(),
            suggested_target_path: "/project/src/foo.rs".into(),
            nodes: vec![
                group(
                    10,
                    "struct Foo and impls",
                    vec![
                        leaf(1, "struct Foo", true),
                        leaf(2, "impl Foo", false),
                        leaf(3, "impl Display for Foo", false),
                    ],
                ),
                leaf(4, "fn bar()", false),
                group(11, "trait Baz and impls", vec![leaf(5, "trait Baz", false)]),
            ],
        }
    }

    #[test]
    fn move_items_tri_state_group_propagation() {
        let mut tree = MoveItemTree::new(data().nodes);
        assert_eq!(tree.state(10), Some(ToggleState::Indeterminate));
        assert_eq!(tree.state(1), Some(ToggleState::Selected));
        assert_eq!(tree.state(11), Some(ToggleState::Unselected));
        assert_eq!(tree.selected_ids(), [1]);

        // Toggling an indeterminate group includes every child.
        let new_state = tree.state(10).unwrap().inverse();
        assert!(tree.set_included(10, new_state.selected()));
        assert_eq!(tree.state(10), Some(ToggleState::Selected));
        assert_eq!(tree.selected_ids(), [1, 2, 3]);

        // Excluding one child makes the group indeterminate again.
        assert!(tree.set_included(2, false));
        assert_eq!(tree.state(10), Some(ToggleState::Indeterminate));
        assert_eq!(tree.selected_ids(), [1, 3]);

        // Excluding the remaining children unselects the group.
        tree.set_included(1, false);
        tree.set_included(3, false);
        assert_eq!(tree.state(10), Some(ToggleState::Unselected));
        assert!(!tree.set_included(10, false));

        // Including the last child of a group selects the group.
        tree.set_included(4, true);
        tree.set_included(5, true);
        assert_eq!(tree.state(11), Some(ToggleState::Selected));
        assert_eq!(tree.selected_ids(), [4, 5]);

        tree.set_included(10, true);
        tree.set_included(10, false);
        assert_eq!(tree.selected_ids(), [4, 5]);
        assert!(!tree.set_included(99, true));
        assert_eq!(tree.state(99), None);
    }

    #[test]
    fn move_items_selected_group_selects_children() {
        let mut nodes = data().nodes;
        nodes[2].selected = true;
        let tree = MoveItemTree::new(nodes);
        assert_eq!(tree.selected_ids(), [1, 5]);
        assert_eq!(tree.state(11), Some(ToggleState::Selected));
    }

    #[test]
    fn move_items_visible_rows_follow_expansion() {
        let mut tree = MoveItemTree::new(data().nodes);
        let ids = |tree: &MoveItemTree| -> Vec<(u32, usize)> {
            tree.visible_rows()
                .iter()
                .map(|row| (row.node.id, row.depth))
                .collect()
        };
        assert_eq!(ids(&tree), [(10, 0), (4, 0), (11, 0)]);
        tree.toggle_expanded(10);
        assert_eq!(
            ids(&tree),
            [(10, 0), (1, 1), (2, 1), (3, 1), (4, 0), (11, 0)]
        );
        let rows = tree.visible_rows();
        assert!(rows[0].expanded);
        assert_eq!(rows[0].state, ToggleState::Indeterminate);
        assert_eq!(rows[1].state, ToggleState::Selected);
        tree.toggle_expanded(10);
        assert_eq!(ids(&tree), [(10, 0), (4, 0), (11, 0)]);
    }

    #[test]
    fn move_items_target_path_validation() {
        let source = "/project/src/foo.rs";
        assert!(!is_valid_target(source, source, 1));
        assert!(!is_valid_target(source, "/project/src/bar", 1));
        assert!(!is_valid_target(source, "/project/src/bar.txt", 1));
        assert!(!is_valid_target(source, "/project/src/bar.rs", 0));
        assert!(is_valid_target(source, "/project/src/bar.rs", 1));
        assert!(is_valid_target(source, "/project/src/foo/bar.rs", 2));

        let mut form = MoveItemsForm::new(&data());
        assert!(!form.can_submit());
        form.target_path = "/project/src/bar.rs ".into();
        assert!(form.can_submit());
        form.tree.set_included(1, false);
        assert!(!form.can_submit());
        form.tree.set_included(4, true);
        assert!(form.can_submit());
    }

    #[test]
    fn move_items_stem_selection() {
        let path = "/project/src/foo.rs";
        assert_eq!(&path[stem_selection(path)], "foo");
        assert_eq!(stem_selection("foo.rs"), 0..3);
        assert_eq!(stem_selection("/a/b"), 3..4);
        assert_eq!(stem_selection("C:\\src\\lib.rs"), 7..10);
        assert_eq!(stem_selection("/src/"), 5..5);
        assert_eq!(stem_selection("/src/.rs"), 5..5);
    }

    #[test]
    fn move_items_apply_payload() {
        let mut form = MoveItemsForm::new(&data());
        form.target_path = "/project/src/bar.rs".into();
        form.tree.set_included(11, true);
        form.search_for_references = false;
        assert_eq!(
            serde_json::to_value(form.apply_params("s-2", false)).unwrap(),
            json!({
                "sessionId": "s-2",
                "input": {
                    "kind": "moveItems",
                    "targetPath": "/project/src/bar.rs",
                    "selected": [1, 5],
                    "searchForReferences": false,
                },
                "forceIgnoreConflicts": false,
            })
        );
    }

    #[test]
    fn move_items_parses_prepared_data() {
        let data: MoveItemsData = serde_json::from_value(json!({
            "sourceFilePath": "/p/src/lib.rs",
            "suggestedTargetPath": "/p/src/lib.rs",
            "nodes": [
                {
                    "id": 0, "label": "struct S and impls", "kind": "group", "iconKind": "Struct",
                    "isHelperGroup": true, "selected": false,
                    "children": [
                        { "id": 1, "label": "struct S", "kind": "struct", "iconKind": "Struct",
                          "isHelperGroup": false, "selected": true },
                        { "id": 2, "label": "impl S", "kind": "impl", "iconKind": "Impl",
                          "isHelperGroup": false, "selected": true },
                    ],
                },
                { "id": 3, "label": "mod m", "kind": "mod", "iconKind": "Module",
                  "isHelperGroup": false, "selected": false },
            ],
        }))
        .unwrap();
        let form = MoveItemsForm::new(&data);
        assert!(form.search_for_references);
        assert_eq!(form.tree.state(0), Some(ToggleState::Selected));
        assert_eq!(form.tree.selected_ids(), [1, 2]);
        assert_eq!(icon_for_kind(IconKind::Module), Some(IconName::Folder));
    }
}
