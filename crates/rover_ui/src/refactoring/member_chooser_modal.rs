//! Member chooser for Generate Constructor/Getter/Setter and Implement Members.
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/ui.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/implementMembers/ui.kt

use editor::{Editor, EditorEvent};
use gpui::{
    App, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Task,
    WeakEntity, Window,
};
use ui::{Checkbox, Modal, ModalFooter, ModalHeader, Section, ToggleState, prelude::*};
use workspace::{ModalView, Workspace};

use super::{
    change_signature_modal::{
        ApplyOutcome, ValidationState, render_conflicts, render_input, render_status_banner,
        single_line_editor,
    },
    choosers::{SelectionHandoff, hand_off_selection},
};
use crate::{
    RoverClient,
    editor_actions::show_error_toast,
    protocol::{
        self, ExtractTraitMember, IconKind, MemberChooserData, MemberChooserInput,
        MemberChooserItem, RefactoringApplyParams, RefactoringApplyResult, RefactoringUserInput,
    },
};

/// The icon shown for an item of the given kind.
pub fn icon_for_kind(kind: IconKind) -> IconName {
    match kind {
        IconKind::Function
        | IconKind::Method
        | IconKind::ImplementingMethod
        | IconKind::OverridingMethod
        | IconKind::RecursiveCall
        | IconKind::Implemented => IconName::Code,
        IconKind::Struct | IconKind::Union | IconKind::CargoGenerate | IconKind::WasmPack => {
            IconName::Box
        }
        IconKind::Enum | IconKind::EnumVariant => IconName::ListTree,
        IconKind::Trait | IconKind::Impl => IconName::Blocks,
        IconKind::TypeAlias => IconName::Link,
        IconKind::Field => IconName::SquareDot,
        IconKind::Constant | IconKind::MutStatic | IconKind::StaticMark | IconKind::FinalMark => {
            IconName::Hash
        }
        IconKind::Module => IconName::Folder,
        IconKind::Crate => IconName::BoxOpen,
        IconKind::Macro
        | IconKind::Macro2
        | IconKind::ProcMacro
        | IconKind::MacroExpansion
        | IconKind::Attribute => IconName::Sparkle,
        IconKind::Rust | IconKind::RustFile | IconKind::MainRs | IconKind::ModRs => {
            IconName::FileRust
        }
        IconKind::MutArgument | IconKind::MutBinding => IconName::Pencil,
        IconKind::TestMark => IconName::PlayOutlined,
        IconKind::DocsMark => IconName::Book,
        IconKind::FeatureCheckedMark => IconName::Check,
        IconKind::FeatureUncheckedMark | IconKind::VisibilitySort | IconKind::Unknown => {
            IconName::Circle
        }
        IconKind::FeaturesSettings | IconKind::Gear | IconKind::GearAnimated => IconName::Settings,
        IconKind::GearOff => IconName::Power,
        IconKind::Repl => IconName::ReplNeutral,
    }
}

/// A member that can be checked in a member list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectableMember {
    pub id: u32,
    pub label: SharedString,
    pub icon_kind: Option<IconKind>,
    pub selected: bool,
}

impl From<&MemberChooserItem> for SelectableMember {
    fn from(item: &MemberChooserItem) -> Self {
        Self {
            id: item.id,
            label: item.label.clone().into(),
            icon_kind: item.icon_kind,
            selected: item.selected_by_default,
        }
    }
}

impl From<&ExtractTraitMember> for SelectableMember {
    fn from(member: &ExtractTraitMember) -> Self {
        Self {
            id: member.id,
            label: member.label.clone().into(),
            icon_kind: member.icon_kind,
            selected: member.selected,
        }
    }
}

/// The checked state of a flat list of members.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemberSelection {
    members: Vec<SelectableMember>,
}

impl MemberSelection {
    pub fn new(members: Vec<SelectableMember>) -> Self {
        Self { members }
    }

    pub fn members(&self) -> &[SelectableMember] {
        &self.members
    }

    pub fn is_selected(&self, id: u32) -> bool {
        self.members
            .iter()
            .any(|member| member.id == id && member.selected)
    }

    /// Checks or unchecks member `id`, returning whether its state changed.
    pub fn set_selected(&mut self, id: u32, selected: bool) -> bool {
        self.members
            .iter_mut()
            .find(|member| member.id == id && member.selected != selected)
            .map(|member| member.selected = selected)
            .is_some()
    }

    pub fn toggle(&mut self, id: u32) -> bool {
        let selected = self.is_selected(id);
        self.set_selected(id, !selected)
    }

    /// Checks or unchecks the members at `indices`, returning whether anything changed.
    pub fn set_all_at(&mut self, indices: &[usize], selected: bool) -> bool {
        let mut changed = false;
        for &ix in indices {
            if let Some(member) = self.members.get_mut(ix)
                && member.selected != selected
            {
                member.selected = selected;
                changed = true;
            }
        }
        changed
    }

    pub fn set_all(&mut self, selected: bool) -> bool {
        let indices: Vec<usize> = (0..self.members.len()).collect();
        self.set_all_at(&indices, selected)
    }

    /// The ids of the checked members, in list order.
    pub fn selected_ids(&self) -> Vec<u32> {
        self.members
            .iter()
            .filter(|member| member.selected)
            .map(|member| member.id)
            .collect()
    }

    pub fn has_selection(&self) -> bool {
        self.members.iter().any(|member| member.selected)
    }

    /// The state of a checkbox standing for all members.
    pub fn overall_state(&self) -> ToggleState {
        let selected = self.members.iter().filter(|member| member.selected).count();
        if selected == 0 {
            ToggleState::Unselected
        } else if selected == self.members.len() {
            ToggleState::Selected
        } else {
            ToggleState::Indeterminate
        }
    }

    /// Indices of the members whose label contains every whitespace-separated word of `query`,
    /// ignoring case.
    pub fn matching(&self, query: &str) -> Vec<usize> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        self.members
            .iter()
            .enumerate()
            .filter(|(_, member)| {
                let label = member.label.to_lowercase();
                words.iter().all(|word| label.contains(word.as_str()))
            })
            .map(|(ix, _)| ix)
            .collect()
    }
}

/// A checkbox row showing the icon and signature of a member.
pub(crate) fn render_member_row(
    id_prefix: &'static str,
    member: &SelectableMember,
    on_toggle: impl Fn(&ToggleState, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    h_flex()
        .gap_2()
        .px_1()
        .py_0p5()
        .child(
            Checkbox::new((id_prefix, member.id as usize), member.selected.into())
                .on_click(on_toggle),
        )
        .child(
            Icon::new(icon_for_kind(member.icon_kind.unwrap_or(IconKind::Unknown)))
                .size(IconSize::Small)
                .color(Color::Muted),
        )
        .child(
            Label::new(member.label.clone())
                .buffer_font(cx)
                .size(LabelSize::Small)
                .truncate(),
        )
}

/// The members chosen in the modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberChooserForm {
    pub title: SharedString,
    pub parent_name: SharedString,
    pub parent_icon_kind: Option<IconKind>,
    pub allow_empty_selection: bool,
    pub selection: MemberSelection,
    pub filter: String,
}

impl MemberChooserForm {
    pub fn new(data: &MemberChooserData) -> Self {
        Self {
            title: data.title.clone().into(),
            parent_name: data.parent_name.clone().into(),
            parent_icon_kind: data.parent_icon_kind,
            allow_empty_selection: data.allow_empty_selection,
            selection: MemberSelection::new(data.members.iter().map(Into::into).collect()),
            filter: String::new(),
        }
    }

    pub fn visible(&self) -> Vec<usize> {
        self.selection.matching(&self.filter)
    }

    /// Checks or unchecks every member that matches the filter.
    pub fn set_visible(&mut self, selected: bool) -> bool {
        let visible = self.visible();
        self.selection.set_all_at(&visible, selected)
    }

    pub fn can_confirm(&self) -> bool {
        self.allow_empty_selection || self.selection.has_selection()
    }

    pub fn input(&self) -> MemberChooserInput {
        MemberChooserInput {
            selected: self.selection.selected_ids(),
        }
    }

    pub fn apply_params(
        &self,
        session_id: &str,
        force_ignore_conflicts: bool,
    ) -> RefactoringApplyParams {
        RefactoringApplyParams {
            session_id: session_id.to_string(),
            input: RefactoringUserInput::MemberChooser(self.input()),
            force_ignore_conflicts,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Choosing,
    Conflicts(Vec<String>),
}

/// Lets the user pick the fields or trait members to generate code for.
pub struct MemberChooserModal {
    client: RoverClient,
    session_id: String,
    workspace: WeakEntity<Workspace>,
    editor: Option<WeakEntity<Editor>>,
    form: MemberChooserForm,
    filter_editor: Entity<Editor>,
    stage: Stage,
    apply_error: Option<String>,
    focus_handle: FocusHandle,
    apply_task: Option<Task<()>>,
    _subscription: Subscription,
}

impl MemberChooserModal {
    /// Opens the chooser, or applies the refactoring right away when there is nothing to choose.
    pub fn toggle(
        workspace: &mut Workspace,
        client: RoverClient,
        session_id: String,
        data: MemberChooserData,
        editor: Option<Entity<Editor>>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let weak_workspace = workspace.weak_handle();
        let editor = editor.map(|editor| editor.downgrade());
        if data.members.is_empty() {
            let form = MemberChooserForm::new(&data);
            let request = client
                .request::<protocol::RefactoringApply>(form.apply_params(&session_id, false), cx);
            window
                .spawn(cx, async move |cx| {
                    let result = request.await;
                    cx.update(|window, cx| {
                        finish_apply(&weak_workspace, editor, result, window, cx)
                    })
                })
                .detach_and_log_err(cx);
            return;
        }
        workspace.toggle_modal(window, cx, |window, cx| {
            Self::new(client, session_id, data, weak_workspace, editor, window, cx)
        });
    }

    pub fn new(
        client: RoverClient,
        session_id: String,
        data: MemberChooserData,
        workspace: WeakEntity<Workspace>,
        editor: Option<WeakEntity<Editor>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter_editor = single_line_editor("", window, cx);
        filter_editor.update(cx, |editor, cx| {
            editor.set_placeholder_text("Filter members…", window, cx)
        });
        let subscription = cx.subscribe(&filter_editor, |this, editor, event, cx| {
            if matches!(event, EditorEvent::BufferEdited) {
                this.form.filter = editor.read(cx).text(cx);
                cx.notify();
            }
        });
        Self {
            client,
            session_id,
            workspace,
            editor,
            form: MemberChooserForm::new(&data),
            filter_editor,
            stage: Stage::Choosing,
            apply_error: None,
            focus_handle: cx.focus_handle(),
            apply_task: None,
            _subscription: subscription,
        }
    }

    pub fn form(&self) -> &MemberChooserForm {
        &self.form
    }

    fn toggle_member(&mut self, id: u32, selected: bool, cx: &mut Context<Self>) {
        if self.form.selection.set_selected(id, selected) {
            self.apply_error = None;
            cx.notify();
        }
    }

    fn set_visible(&mut self, selected: bool, cx: &mut Context<Self>) {
        if self.form.set_visible(selected) {
            self.apply_error = None;
            cx.notify();
        }
    }

    fn apply(&mut self, force_ignore_conflicts: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.apply_task.is_some() || !self.form.can_confirm() {
            return;
        }
        let request = self.client.request::<protocol::RefactoringApply>(
            self.form
                .apply_params(&self.session_id, force_ignore_conflicts),
            cx,
        );
        self.apply_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            this.update_in(cx, |this, window, cx| this.finish(result, window, cx))
                .ok();
        }));
        cx.notify();
    }

    fn finish(
        &mut self,
        result: anyhow::Result<RefactoringApplyResult>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_task = None;
        let handoff = result.as_ref().ok().and_then(SelectionHandoff::from_result);
        match ApplyOutcome::new(result) {
            ApplyOutcome::Applied => {
                cx.emit(DismissEvent);
                if let Some(handoff) = handoff {
                    let workspace = self.workspace.clone();
                    let editor = self.editor.clone();
                    window.defer(cx, move |window, cx| {
                        hand_off_selection(workspace, editor, handoff, window, cx)
                    });
                }
            }
            ApplyOutcome::Conflicts(conflicts) => self.stage = Stage::Conflicts(conflicts),
            ApplyOutcome::Failed(error) => {
                self.stage = Stage::Choosing;
                self.apply_error = Some(error);
            }
        }
        cx.notify();
    }

    fn confirm(&mut self, _: &menu::Confirm, window: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Choosing => self.apply(false, window, cx),
            Stage::Conflicts(_) => {
                self.stage = Stage::Choosing;
                window.focus(&self.filter_editor.focus_handle(cx), cx);
                self.apply(true, window, cx);
            }
        }
    }

    fn cancel(&mut self, _: &menu::Cancel, window: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Choosing => cx.emit(DismissEvent),
            Stage::Conflicts(_) => {
                self.stage = Stage::Choosing;
                window.focus(&self.filter_editor.focus_handle(cx), cx);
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

    fn render_parent(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .gap_2()
            .px_1()
            .child(
                Checkbox::new("member-chooser-parent", self.form.selection.overall_state())
                    .on_click(cx.listener(|this, state: &ToggleState, _, cx| {
                        this.set_visible(state.selected(), cx)
                    })),
            )
            .child(
                Icon::new(icon_for_kind(
                    self.form.parent_icon_kind.unwrap_or(IconKind::Unknown),
                ))
                .size(IconSize::Small)
                .color(Color::Muted),
            )
            .child(Label::new(self.form.parent_name.clone()).buffer_font(cx))
    }

    fn render_members(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let visible = self.form.visible();
        let rows = visible.iter().filter_map(|&ix| {
            let member = self.form.selection.members().get(ix)?;
            let id = member.id;
            let this = cx.entity().downgrade();
            Some(render_member_row(
                "member-chooser-member",
                member,
                move |state, _, cx| {
                    this.update(cx, |this, cx| this.toggle_member(id, state.selected(), cx))
                        .ok();
                },
                cx,
            ))
        });
        v_flex()
            .id("member-chooser-members")
            .pl_4()
            .max_h(rems(20.))
            .overflow_y_scroll()
            .children(rows)
            .when(visible.is_empty(), |this| {
                this.child(
                    div().p_2().child(
                        Label::new("No matching members")
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    ),
                )
            })
    }

    fn render_choosing(&self, cx: &mut Context<Self>) -> Section {
        Section::new().child(
            v_flex()
                .gap_2()
                .child(render_input(&self.filter_editor, true, cx))
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            Button::new("member-chooser-select-all", "Select All")
                                .label_size(LabelSize::Small)
                                .on_click(cx.listener(|this, _, _, cx| this.set_visible(true, cx))),
                        )
                        .child(
                            Button::new("member-chooser-deselect-all", "Deselect All")
                                .label_size(LabelSize::Small)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.set_visible(false, cx)),
                                ),
                        ),
                )
                .child(self.render_parent(cx))
                .child(self.render_members(cx))
                .children(render_status_banner(
                    &ValidationState::valid(),
                    self.apply_error.as_deref(),
                )),
        )
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> ModalFooter {
        let (confirm_label, confirm_disabled) = match self.stage {
            Stage::Choosing => ("OK", !self.form.can_confirm()),
            Stage::Conflicts(_) => ("Continue", false),
        };
        ModalFooter::new().end_slot(
            h_flex()
                .gap_1()
                .child(Button::new("member-chooser-cancel", "Cancel").on_click(
                    cx.listener(|this, _, window, cx| this.cancel(&menu::Cancel, window, cx)),
                ))
                .child(
                    Button::new("member-chooser-confirm", confirm_label)
                        .style(ButtonStyle::Filled)
                        .disabled(confirm_disabled || self.apply_task.is_some())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.confirm(&menu::Confirm, window, cx)
                        })),
                ),
        )
    }
}

/// Reports the result of an apply request made without a modal.
fn finish_apply(
    workspace: &WeakEntity<Workspace>,
    editor: Option<WeakEntity<Editor>>,
    result: anyhow::Result<RefactoringApplyResult>,
    window: &mut Window,
    cx: &mut App,
) {
    let handoff = result.as_ref().ok().and_then(SelectionHandoff::from_result);
    match ApplyOutcome::new(result) {
        ApplyOutcome::Applied => {
            if let Some(handoff) = handoff {
                hand_off_selection(workspace.clone(), editor, handoff, window, cx);
            }
        }
        ApplyOutcome::Conflicts(conflicts) => {
            show_error_toast::<MemberChooserModal>(workspace, conflicts.join("\n"), cx)
        }
        ApplyOutcome::Failed(error) => show_error_toast::<MemberChooserModal>(workspace, error, cx),
    }
}

impl EventEmitter<DismissEvent> for MemberChooserModal {}
impl ModalView for MemberChooserModal {}

impl Focusable for MemberChooserModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.stage {
            Stage::Choosing => self.filter_editor.focus_handle(cx),
            Stage::Conflicts(_) => self.focus_handle.clone(),
        }
    }
}

impl Render for MemberChooserModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (headline, section) = match &self.stage {
            Stage::Choosing => (self.form.title.clone(), self.render_choosing(cx)),
            Stage::Conflicts(conflicts) => {
                if !self.focus_handle.contains_focused(window, cx) {
                    window.focus(&self.focus_handle, cx);
                }
                (
                    "Problems Detected".into(),
                    Section::new().child(render_conflicts(conflicts)),
                )
            }
        };
        v_flex()
            .key_context("MemberChooserModal")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::cancel_editor))
            .elevation_3(cx)
            .w(rems(34.))
            .child(
                Modal::new("member-chooser", None)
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

    fn item(id: u32, label: &str, selected_by_default: bool) -> MemberChooserItem {
        MemberChooserItem {
            id,
            label: label.into(),
            icon_kind: Some(IconKind::Field),
            selected_by_default,
        }
    }

    fn data(allow_empty_selection: bool) -> MemberChooserData {
        MemberChooserData {
            title: "Generate Getters".into(),
            parent_name: "Point".into(),
            parent_icon_kind: Some(IconKind::Struct),
            allow_empty_selection,
            members: vec![
                item(0, "x: i32", true),
                item(1, "y: i32", true),
                item(2, "label: String", false),
            ],
        }
    }

    #[test]
    fn member_chooser_preselects_defaults() {
        let form = MemberChooserForm::new(&data(false));
        assert_eq!(form.selection.selected_ids(), [0, 1]);
        assert_eq!(form.selection.overall_state(), ToggleState::Indeterminate);
        assert_eq!(form.title, "Generate Getters");
        assert!(form.can_confirm());
    }

    #[test]
    fn member_chooser_toggles() {
        let mut form = MemberChooserForm::new(&data(false));
        assert!(form.selection.toggle(2));
        assert_eq!(form.selection.overall_state(), ToggleState::Selected);
        assert!(!form.selection.set_selected(2, true));
        assert!(form.selection.set_selected(0, false));
        assert!(!form.selection.set_selected(42, true));
        assert_eq!(form.selection.selected_ids(), [1, 2]);

        assert!(form.selection.set_all(false));
        assert!(!form.selection.set_all(false));
        assert_eq!(form.selection.overall_state(), ToggleState::Unselected);
        assert!(!form.can_confirm());

        assert!(form.set_visible(true));
        assert_eq!(form.selection.selected_ids(), [0, 1, 2]);
    }

    #[test]
    fn member_chooser_filter_limits_select_all() {
        let mut form = MemberChooserForm::new(&data(true));
        form.selection.set_all(false);
        form.filter = " I32 ".into();
        assert_eq!(form.visible(), [0, 1]);
        form.filter = "x i32".into();
        assert_eq!(form.visible(), [0]);
        assert!(form.set_visible(true));
        assert_eq!(form.selection.selected_ids(), [0]);
        form.filter = "nothing".into();
        assert!(form.visible().is_empty());
        assert!(!form.set_visible(false));
        form.filter.clear();
        assert_eq!(form.visible(), [0, 1, 2]);
    }

    #[test]
    fn member_chooser_allow_empty_selection() {
        let mut form = MemberChooserForm::new(&data(true));
        form.selection.set_all(false);
        assert!(form.can_confirm());
        assert_eq!(
            serde_json::to_value(form.apply_params("s-3", false)).unwrap(),
            json!({
                "sessionId": "s-3",
                "input": { "kind": "memberChooser", "selected": [] },
                "forceIgnoreConflicts": false,
            })
        );
    }

    #[test]
    fn member_chooser_payload_keeps_member_order() {
        let mut form = MemberChooserForm::new(&data(false));
        form.selection.set_selected(0, false);
        form.selection.set_selected(2, true);
        form.selection.set_selected(0, true);
        let params = form.apply_params("s-1", true);
        assert!(params.force_ignore_conflicts);
        assert_eq!(
            params.input,
            RefactoringUserInput::MemberChooser(MemberChooserInput {
                selected: vec![0, 1, 2]
            })
        );
    }

    #[test]
    fn member_chooser_icons() {
        assert_eq!(icon_for_kind(IconKind::Field), IconName::SquareDot);
        assert_eq!(icon_for_kind(IconKind::Method), IconName::Code);
        assert_eq!(icon_for_kind(IconKind::Trait), IconName::Blocks);
        assert_eq!(icon_for_kind(IconKind::Unknown), IconName::Circle);
    }
}
