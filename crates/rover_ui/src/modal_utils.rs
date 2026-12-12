//! Building blocks shared by the Rover modals: cancel handling, footers, single-line inputs and
//! debounced validation.

use std::time::Duration;

use anyhow::Result;
use editor::Editor;
use gpui::{App, Entity, Hsla, InteractiveElement, Task, Window};
use language::Buffer;
use lsp::Uri;
use ui::{ModalFooter, prelude::*};

use crate::{editor_actions::document_uri, protocol::IconKind};

/// Registers `cancel` for both `menu::Cancel` and `editor::actions::Cancel`, so that pressing
/// escape inside one of the modal's editors behaves like cancelling the modal itself.
pub(crate) trait ModalCancelExt: InteractiveElement + Sized {
    #[track_caller]
    fn on_cancel<V: 'static>(
        self,
        cancel: fn(&mut V, &menu::Cancel, &mut Window, &mut Context<V>),
        cx: &mut Context<V>,
    ) -> Self {
        self.on_action(cx.listener(cancel)).on_action(cx.listener(
            move |this, _: &editor::actions::Cancel, window, cx| {
                cancel(this, &menu::Cancel, window, cx)
            },
        ))
    }
}

impl<E: InteractiveElement> ModalCancelExt for E {}

/// A footer with a "Cancel" button and a filled confirm button.
pub(crate) fn render_footer<V: 'static>(
    cancel_id: impl Into<ElementId>,
    confirm_id: impl Into<ElementId>,
    confirm_label: &'static str,
    confirm_disabled: bool,
    cancel: impl Fn(&mut V, &menu::Cancel, &mut Window, &mut Context<V>) + 'static,
    confirm: impl Fn(&mut V, &menu::Confirm, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> ModalFooter {
    ModalFooter::new().end_slot(
        h_flex()
            .gap_1()
            .child(Button::new(cancel_id, "Cancel").on_click(
                cx.listener(move |this, _, window, cx| cancel(this, &menu::Cancel, window, cx)),
            ))
            .child(
                Button::new(confirm_id, confirm_label)
                    .style(ButtonStyle::Filled)
                    .disabled(confirm_disabled)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        confirm(this, &menu::Confirm, window, cx)
                    })),
            ),
    )
}

/// Waits for `delay`, then sends the request built by `request` and hands its result to `finish`.
pub(crate) fn spawn_validation<V: 'static, R: 'static>(
    delay: Duration,
    request: impl FnOnce(&mut V, &mut Context<V>) -> Task<Result<R>> + 'static,
    finish: impl FnOnce(&mut V, Result<R>, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> Task<()> {
    cx.spawn(async move |this, cx| {
        if !delay.is_zero() {
            cx.background_executor().timer(delay).await;
        }
        let Ok(request) = this.update(cx, request) else {
            return;
        };
        let result = request.await;
        this.update(cx, |this, cx| finish(this, result, cx)).ok();
    })
}

pub(crate) fn single_line_editor(text: &str, window: &mut Window, cx: &mut App) -> Entity<Editor> {
    new_single_line_editor(None, text, window, cx)
}

pub(crate) fn single_line_editor_with_placeholder(
    placeholder: &str,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Editor> {
    new_single_line_editor(Some(placeholder), text, window, cx)
}

fn new_single_line_editor(
    placeholder: Option<&str>,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Editor> {
    cx.new(|cx| {
        let mut editor = Editor::single_line(window, cx);
        if let Some(placeholder) = placeholder {
            editor.set_placeholder_text(placeholder, window, cx);
        }
        if !text.is_empty() {
            editor.set_text(text, window, cx);
        }
        editor
    })
}

/// A bordered frame around a single-line editor.
pub(crate) fn render_input(editor: &Entity<Editor>, cx: &App) -> Div {
    input_frame(editor, cx.theme().colors().border, cx)
}

/// The subtler input frame of the refactoring dialogs, dimmed when the input is read-only.
pub(crate) fn render_refactoring_input(editor: &Entity<Editor>, enabled: bool, cx: &App) -> Div {
    input_frame(editor, cx.theme().colors().border_variant, cx)
        .when(!enabled, |this| this.opacity(0.5))
}

fn input_frame(editor: &Entity<Editor>, border_color: Hsla, cx: &App) -> Div {
    div()
        .w_full()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(border_color)
        .bg(cx.theme().colors().editor_background)
        .child(editor.clone())
}

/// The buffer of `editor` that holds the document at `uri`.
pub(crate) fn buffer_for_uri(editor: &Editor, uri: &Uri, cx: &App) -> Option<Entity<Buffer>> {
    editor
        .buffer()
        .read(cx)
        .all_buffers_iter()
        .find(|buffer| document_uri(buffer.read(cx), cx).as_ref() == Some(uri))
}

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
