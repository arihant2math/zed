//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/implementMembers/impl.kt

use std::cell::Ref;

use parking_lot::RwLock;
use rover_base::bundle::RsBundle;
use rover_base::settings::RsCodeInsightSettings;
use rover_base::text::{TextRange, TextSize};
use rover_core::import::ImportCandidate;
use rover_core::macros::RsExpandedElement;
use rover_core::presentation::{ImportingPsiRenderer, PsiRenderingOptions, RsPsiRendererExt};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::{
    AnyRsAbstractable, PsiElementExt, RsBlockExt, RsConstantExt, RsMembersExt, RsNamedElement,
    RsTraitOrImplExt, RsTraitRefExt, TraitImplementationInfo,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::KnownItemsRsElementExt;
use rover_core::resolve::ref_::path_psi_subst;
use rover_core::types::BoundElement;
use rover_core::types::extensions::ExtensionsRsTypeReferenceExt;
use rover_core::types::infer::fold::FoldExt;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_db::edit::PsiTransaction;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayType, RsBlock, RsBlockExpr, RsConstant, RsExpr, RsImplItem, RsMembers, RsTraitItem,
    RsTraitRef, RsTypeAlias, RsTypeArgumentList,
};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::FxHashMap;

use crate::fixes::add_remaining_arms_fix::add_reformat_edit;
use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::{ActionContext, flush_and_commit};
use crate::framework::editor::{Editor, ErrorHint};
use crate::framework::refactoring::TraitMemberChooserUi;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::refactoring::implement_members::ui::show_trait_member_chooser;
use crate::utils::import::import_candidates;
use crate::utils::rs_default_value_builder::RsDefaultValueBuilder;

/// Lets the user choose the missing members of the trait implemented by `impl_` and inserts
/// them. Shows a hint in `editor` if there is nothing to implement.
pub fn generate_trait_members(
    db: &RoverDb,
    impl_: &PsiNode<RsImplItem>,
    editor: Option<&mut Editor>,
    ui: &mut (impl TraitMemberChooserUi + ?Sized),
    transaction: &mut PsiTransaction,
) {
    let trait_ref = impl_.trait_ref(db);
    let Some((impl_info, trait_)) = find_members_to_implement(db, impl_, trait_ref.as_ref()) else {
        if let Some(editor) = editor {
            editor.add_error_hint(ErrorHint {
                text: RsBundle::message("hint.text.no.members.to.implement.have.been.found", &[]),
                position: None,
            });
        }
        return;
    };

    let chosen = show_trait_member_chooser(db, ui, &impl_info);
    if chosen.is_empty() {
        return;
    }
    insert_new_trait_members(db, &chosen, impl_, &trait_, editor, transaction);
}

/// Generates missing trait members in a non-interactive way.
pub fn generate_missing_trait_members(
    ctx: &mut ActionContext<'_>,
    impl_: &PsiNode<RsImplItem>,
    trait_ref: &PsiNode<RsTraitRef>,
) {
    let db = ctx.db;
    let Some((impl_info, trait_)) = find_members_to_implement(db, impl_, Some(trait_ref)) else {
        return;
    };
    insert_new_trait_members(
        db,
        &impl_info.missing_implementations,
        impl_,
        &trait_,
        ctx.editor.as_deref_mut(),
        &mut ctx.transaction,
    );
}

fn find_members_to_implement(
    db: &RoverDb,
    impl_: &PsiNode<RsImplItem>,
    trait_ref: Option<&PsiNode<RsTraitRef>>,
) -> Option<(TraitImplementationInfo, BoundElement<PsiNode<RsTraitItem>>)> {
    let trait_ = trait_ref?.resolve_to_bound_trait(db)?;
    let impl_info = TraitImplementationInfo::create(db, &trait_.element, impl_)?;
    if impl_info.declared.is_empty() {
        return None;
    }
    Some((impl_info, trait_))
}

/// A child of the members block, either already there or to be inserted.
struct Slot {
    element: SyntaxElement,
    is_new: bool,
}

/// What happens to a child of the members block when the layout is applied to the tree.
enum Change {
    Keep(SyntaxElement),
    Insert(SyntaxElement),
    Replace(SyntaxElement, SyntaxElement),
    Delete(SyntaxElement),
}

/// A member of the impl together with its position in the trait declaration.
struct PlacedMember {
    anchor: SyntaxElement,
    pos_in_trait: isize,
}

const FORMATTER_INDENT: &str = "    ";
const MAX_LINE_FEEDS: usize = 3;
const FUNCTION_BODY: &str = "{\n        todo!\u{28})\n    }";

fn insert_new_trait_members(
    db: &RoverDb,
    selected: &[AnyRsAbstractable],
    impl_: &PsiNode<RsImplItem>,
    trait_: &BoundElement<PsiNode<RsTraitItem>>,
    editor: Option<&mut Editor>,
    transaction: &mut PsiTransaction,
) {
    if selected.is_empty() {
        return;
    }
    let Some(existing_members) = impl_.members(db) else {
        return;
    };
    let members_syntax = existing_members.syntax(db);
    let Some(lbrace) = members_syntax.children_with_tokens().find_map(|it| {
        it.into_token()
            .filter(|it| it.kind() == SyntaxKind::LBRACE.raw())
    }) else {
        return;
    };

    let factory = RsPsiFactory::new();
    let closing_indent = line_indent(&impl_.syntax(db));
    let member_indent = format!("{closing_indent}{FORMATTER_INDENT}");

    let gen_ = MembersGenerator::new(db, factory, impl_, trait_.clone());
    let template = gen_.create_trait_members(db, selected);
    let mut template = reformat_members(&factory, &simplify_const_exprs(db, &template));
    if member_indent != FORMATTER_INDENT {
        template = reindent_members(&factory, &template, &member_indent);
    }

    let trait_members = trait_.element.expanded_members(db);
    let new_members: Vec<SyntaxNode> = template
        .syntax()
        .children()
        .filter(|it| is_abstractable(it.kind()))
        .collect();

    // [1] First, check if the order of the existingMembers already implemented
    // matches the order of existingMembers in the trait declaration.
    let mut existing: Vec<PlacedMember> = existing_members
        .expanded_members(db)
        .iter()
        .filter_map(|member| {
            let anchor = anchor_of(db, &members_syntax, member)?;
            let pos_in_trait = position_in_trait(db, &trait_members, member);
            Some(PlacedMember {
                anchor,
                pos_in_trait,
            })
        })
        .collect();
    let are_existing_members_in_the_right_order = existing
        .windows(2)
        .all(|pair| pair[0].pos_in_trait <= pair[1].pos_in_trait);

    let mut layout: Vec<Slot> = members_syntax
        .children_with_tokens()
        .map(|element| Slot {
            element,
            is_new: false,
        })
        .collect();
    let new_members_in_trait: Vec<(SyntaxNode, isize)> = new_members
        .iter()
        .map(|new_member| {
            let pos_in_trait =
                AnyRsAbstractable::from_psi_node(PsiNode::new(RsNode::from(new_member.clone())))
                    .map_or(-1, |it| position_in_trait(db, &trait_members, &it));
            (new_member.clone(), pos_in_trait)
        })
        .collect();
    place_new_members(
        &factory,
        &mut layout,
        &mut existing,
        &lbrace,
        are_existing_members_in_the_right_order,
        &new_members_in_trait,
    );
    let selection = new_members.iter().find_map(|new_member| {
        select_target(db, new_member)
            .map(|range| (new_member.clone(), range - new_member.text_range().start()))
    });

    let mut syntax_editor = SyntaxEditor::new(members_syntax.clone());
    let changes = format_layout(&factory, layout, &closing_indent, &member_indent);
    apply_changes(&mut syntax_editor, changes);

    if import_out_of_scope_items(db) {
        import_candidates(
            db,
            &mut syntax_editor,
            &gen_.items_to_import(),
            &existing_members,
        );
    }

    let Some(file_id) = members_syntax.file_id() else {
        tracing::error!("cannot insert trait members into a tree that is not a file");
        return;
    };
    let edit = match syntax_editor.finish() {
        Ok(edit) => edit,
        Err(error) => {
            tracing::error!("cannot insert trait members: {error}");
            return;
        }
    };
    let imports = ranges_inserted_outside(&edit.text_edit, members_syntax.text_range());
    if let Err(error) = transaction.add_file_edit(file_id, edit.text_edit) {
        tracing::error!("cannot insert trait members: {error}");
        return;
    }

    let mut editor = editor.filter(|it| it.file_id() == file_id);
    if let Some((member, range)) = selection
        && let Some(editor) = editor.as_deref_mut()
    {
        select_inserted_member(db, editor, transaction, &edit.new_root, &member, range);
    }

    if imports.is_empty() {
        return;
    }
    let result = flush_and_commit(db, editor.as_deref_mut(), transaction)
        .and_then(|()| add_reformat_edit(db, transaction, file_id, &imports))
        .and_then(|()| flush_and_commit(db, editor, transaction));
    if let Err(error) = result {
        tracing::error!("cannot reformat imported items: {error}");
    }
}

/// The ranges, in the edited text, of the text `edit` inserts outside of `range`.
fn ranges_inserted_outside(edit: &TextEdit, range: TextRange) -> Vec<TextRange> {
    let mut shift = 0i64;
    let mut ranges = Vec::new();
    for indel in edit {
        let inserted = i64::from(u32::from(TextSize::of(&indel.insert)));
        let start = i64::from(u32::from(indel.delete.start())) + shift;
        let outside = indel.delete.end() <= range.start() || indel.delete.start() >= range.end();
        if outside
            && inserted > 0
            && let Ok(start) = u32::try_from(start)
        {
            ranges.push(TextRange::at(
                TextSize::new(start),
                TextSize::new(inserted as u32),
            ));
        }
        shift += inserted - i64::from(u32::from(indel.delete.len()));
    }
    ranges
}

/// Selects `range` (relative to `member`) of the copy of `member` in `new_root`.
fn select_inserted_member(
    db: &RoverDb,
    editor: &mut Editor,
    transaction: &mut PsiTransaction,
    new_root: &SyntaxNode,
    member: &SyntaxNode,
    range: TextRange,
) {
    let member_text = member.text();
    let Some(inserted) = new_root
        .descendants()
        .find(|it| it.kind() == member.kind() && it.text() == member_text)
    else {
        return;
    };
    if let Err(error) = flush_and_commit(db, Some(&mut *editor), transaction) {
        tracing::error!("cannot commit inserted trait members: {error}");
        return;
    }
    let offset = inserted.text_range().start();
    editor.move_caret_to_offset(offset + range.start());
    editor.set_selection(offset + range.start(), offset + range.end());
}

/// Inserts `new_members`, with their positions in the trait declaration, into `layout` the way
/// the members are added to the impl.
fn place_new_members(
    factory: &RsPsiFactory,
    layout: &mut Vec<Slot>,
    existing: &mut Vec<PlacedMember>,
    lbrace: &SyntaxToken,
    are_existing_members_in_the_right_order: bool,
    new_members: &[(SyntaxNode, isize)],
) {
    for (index, (new_member, pos_in_trait)) in new_members.iter().enumerate() {
        let pos_in_trait = *pos_in_trait;

        // If [1] does not hold, the first new member we will append at the end of the implementation.
        // All the other ones will consequently be inserted at the right position in relation to that very first one.
        let anchor_index = if are_existing_members_in_the_right_order || index > 0 {
            existing
                .iter()
                .rposition(|it| it.pos_in_trait < pos_in_trait)
        } else {
            existing.len().checked_sub(1)
        };
        let anchor = match anchor_index {
            Some(anchor_index) => existing[anchor_index].anchor.clone(),
            None => lbrace.clone().into(),
        };
        let Some(anchor_position) = layout.iter().position(|it| it.element == anchor) else {
            tracing::error!("cannot find the anchor of a new member in the impl");
            continue;
        };

        existing.insert(
            anchor_index.map_or(0, |it| it + 1),
            PlacedMember {
                anchor: new_member.clone().into(),
                pos_in_trait,
            },
        );

        let mut added = anchor_position + 1;
        layout.insert(
            added,
            Slot {
                element: new_member.clone().into(),
                is_new: true,
            },
        );
        let added_is_function = new_member.kind() == SyntaxKind::FUNCTION.raw();

        // If the newly added item is a function, we add an extra line between it and each of its siblings.
        let prev = (0..added)
            .rev()
            .find(|&it| is_member_or_macro_call(layout[it].element.kind()));
        if let Some(prev) = prev
            && (layout[prev].element.kind() == SyntaxKind::FUNCTION.raw() || added_is_function)
            && let Some(whitespaces) =
                create_extra_whitespaces_around_function(factory, &layout[prev + 1..added])
        {
            layout.insert(
                added,
                Slot {
                    element: whitespaces.into(),
                    is_new: true,
                },
            );
            added += 1;
        }

        let next = (added + 1..layout.len())
            .find(|&it| is_member_or_macro_call(layout[it].element.kind()));
        if let Some(next) = next
            && (layout[next].element.kind() == SyntaxKind::FUNCTION.raw() || added_is_function)
            && let Some(whitespaces) =
                create_extra_whitespaces_around_function(factory, &layout[added + 1..next])
        {
            layout.insert(
                added + 1,
                Slot {
                    element: whitespaces.into(),
                    is_new: true,
                },
            );
        }
    }
}

fn import_out_of_scope_items(db: &RoverDb) -> bool {
    match db.try_service::<RwLock<RsCodeInsightSettings>>() {
        Some(settings) => settings.read().import_out_of_scope_items,
        None => RsCodeInsightSettings::default().import_out_of_scope_items,
    }
}

fn is_abstractable(kind: RawSyntaxKind) -> bool {
    kind == SyntaxKind::FUNCTION.raw()
        || kind == SyntaxKind::TYPE_ALIAS.raw()
        || kind == SyntaxKind::CONSTANT.raw()
}

fn is_member_or_macro_call(kind: RawSyntaxKind) -> bool {
    is_abstractable(kind) || kind == SyntaxKind::MACRO_CALL.raw()
}

fn is_whitespace(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::WHITE_SPACE.raw()
}

/// The index of the first trait member of the same type and name as `member`, `-1` if there is
/// none.
fn position_in_trait(
    db: &RoverDb,
    trait_members: &[AnyRsAbstractable],
    member: &AnyRsAbstractable,
) -> isize {
    let (kind, name) = (member.element_type(), member.name(db));
    trait_members
        .iter()
        .position(|it| it.element_type() == kind && it.name(db) == name)
        .map_or(-1, |it| it as isize)
}

/// The child of the members block `member` is inserted next to: the outermost macro call the
/// member is expanded from, or the member itself.
fn anchor_of(
    db: &RoverDb,
    members: &SyntaxNode,
    member: &AnyRsAbstractable,
) -> Option<SyntaxElement> {
    let node = match member.psi().expanded_from_recursively(db) {
        Some(call) => call.syntax(db),
        None => member.syntax(db),
    };
    node.ancestors()
        .find(|it| it.parent().as_ref() == Some(members))
        .map(SyntaxElement::from)
}

/// The indentation of the line `node` starts at.
fn line_indent(node: &SyntaxNode) -> String {
    let text = node.root().text();
    let start = usize::from(node.text_range().start()).min(text.len());
    let line_start = text[..start].rfind('\n').map_or(0, |it| it + 1);
    text[line_start..]
        .chars()
        .take_while(|it| *it == ' ' || *it == '\t')
        .collect()
}

/// Members rendered with the indentation of a top-level impl, moved to `indent`.
fn reindent_members(factory: &RsPsiFactory, members: &RsMembers, indent: &str) -> RsMembers {
    let text = members.syntax().text();
    let body = text
        .strip_prefix('{')
        .and_then(|it| it.strip_suffix('}'))
        .unwrap_or(&text);
    let line_start = format!("\n{FORMATTER_INDENT}");
    factory.create_members(&body.replace(&line_start, &format!("\n{indent}")))
}

/// The range of the text of the first added member to select.
fn select_target(db: &RoverDb, member: &SyntaxNode) -> Option<TextRange> {
    let target = match member.kind() {
        kind if kind == SyntaxKind::FUNCTION.raw() => {
            let block = member.children().find_map(RsBlock::cast)?;
            PsiNode::new(block).syntax_tail_stmt(db)?.syntax(db)
        }
        kind if kind == SyntaxKind::TYPE_ALIAS.raw() => RsTypeAlias::cast(member.clone())?
            .type_reference()?
            .syntax()
            .clone(),
        kind if kind == SyntaxKind::CONSTANT.raw() => {
            RsConstant::cast(member.clone())?.expr()?.syntax().clone()
        }
        _ => return None,
    };
    Some(target.text_range())
}

/// Replaces `{ 1 }` to `1`.
fn simplify_const_exprs(db: &RoverDb, template: &RsMembers) -> RsMembers {
    let mut editor = SyntaxEditor::new(template.syntax().clone());
    let mut changed = false;
    for member in template
        .syntax()
        .children()
        .filter(|it| is_abstractable(it.kind()))
    {
        let descendants: Vec<SyntaxNode> = member.descendants().skip(1).collect();
        let const_exprs = descendants
            .iter()
            .filter_map(|it| RsTypeArgumentList::cast(it.clone()))
            .flat_map(|it| it.expr_list().collect::<Vec<_>>())
            .chain(
                descendants
                    .iter()
                    .filter_map(|it| RsArrayType::cast(it.clone()))
                    .filter_map(|it| it.expr()),
            );
        for expr in const_exprs {
            let RsExpr::BlockExpr(block_expr) = &expr else {
                continue;
            };
            let Some(wrapping_expr) = wrapped_expr(db, block_expr) else {
                continue;
            };
            let in_array_type = expr
                .syntax()
                .parent()
                .is_some_and(|it| it.kind() == SyntaxKind::ARRAY_TYPE.raw());
            if !matches!(wrapping_expr, RsExpr::PathExpr(_)) || in_array_type {
                editor.replace(expr.syntax().clone(), wrapping_expr.syntax().clone());
                changed = true;
            }
        }
    }
    if !changed {
        return template.clone();
    }
    match editor.finish() {
        Ok(edit) => edit
            .new_root
            .descendants()
            .find_map(RsMembers::cast)
            .unwrap_or_else(|| template.clone()),
        Err(error) => {
            tracing::error!("cannot simplify const expressions: {error}");
            template.clone()
        }
    }
}

/// Formats the members of `template` the way the formatter formats inserted code.
fn reformat_members(factory: &RsPsiFactory, template: &RsMembers) -> RsMembers {
    let root = template.syntax().root();
    let ranges: Vec<TextRange> = template
        .syntax()
        .children()
        .filter(|it| is_abstractable(it.kind()))
        .map(|it| it.text_range())
        .collect();
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let text = root.text();
    let edit = format_ranges(&*model, &text, &ranges, settings.common_settings());
    if edit.is_empty() {
        return template.clone();
    }
    factory
        .try_create_impl_item(&edit.apply(&text))
        .and_then(|it| it.members())
        .unwrap_or_else(|| template.clone())
}

fn wrapped_expr(db: &RoverDb, block_expr: &RsBlockExpr) -> Option<RsExpr> {
    let block = PsiNode::new(block_expr.block()?);
    block.single_tail_stmt(db)?.syntax_node(db).expr()
}

/// The whitespace to add between two functions (or a function and another member) that are
/// separated by `between` so that they are separated by an empty line.
fn create_extra_whitespaces_around_function(
    factory: &RsPsiFactory,
    between: &[Slot],
) -> Option<SyntaxToken> {
    let line_count: usize = between
        .iter()
        .filter(|it| is_whitespace(&it.element))
        .map(|it| it.element.text().matches('\n').count())
        .sum();
    let extra_line_count = 2usize.saturating_sub(line_count);
    (extra_line_count > 0).then(|| factory.create_whitespace(&"\n".repeat(extra_line_count)))
}

/// Normalizes the whitespace around the new elements of `layout` the way the formatter would:
/// every member is on its own line, indented by `member_indent`. Like the
/// `parentDependentLFSpacing` after `{` and before `}` of members, a block that stays on one line
/// (a single member without line breaks) only gets spaces inside its braces.
fn format_layout(
    factory: &RsPsiFactory,
    layout: Vec<Slot>,
    closing_indent: &str,
    member_indent: &str,
) -> Vec<Change> {
    let member_count = layout
        .iter()
        .filter(|slot| {
            !is_whitespace(&slot.element)
                && slot.element.kind() != SyntaxKind::LBRACE.raw()
                && slot.element.kind() != SyntaxKind::RBRACE.raw()
        })
        .count();
    let is_one_line = member_count <= 1
        && layout
            .iter()
            .all(|slot| !slot.element.text().contains('\n'));
    let mut changes = Vec::new();
    let mut run: Vec<Slot> = Vec::new();
    let mut prev_is_new = false;
    let mut prev_is_opening = false;
    for slot in layout {
        if is_whitespace(&slot.element) {
            run.push(slot);
            continue;
        }
        let is_closing = slot.element.kind() == SyntaxKind::RBRACE.raw();
        let touches_new = prev_is_new || slot.is_new || run.iter().any(|it| it.is_new);
        if touches_new && is_one_line {
            changes.extend(format_gap(factory, run.drain(..), " "));
        } else if touches_new {
            let line_feeds = if is_closing || prev_is_opening {
                1
            } else {
                run.iter()
                    .map(|it| it.element.text().matches('\n').count())
                    .sum::<usize>()
                    .clamp(1, MAX_LINE_FEEDS)
            };
            let indent = if is_closing {
                closing_indent
            } else {
                member_indent
            };
            changes.extend(format_gap(
                factory,
                run.drain(..),
                &format!("{}{indent}", "\n".repeat(line_feeds)),
            ));
        } else {
            changes.extend(run.drain(..).map(|it| Change::Keep(it.element)));
        }
        prev_is_new = slot.is_new;
        prev_is_opening = slot.element.kind() == SyntaxKind::LBRACE.raw();
        changes.push(if slot.is_new {
            Change::Insert(slot.element)
        } else {
            Change::Keep(slot.element)
        });
    }
    changes.extend(run.into_iter().map(|it| Change::Keep(it.element)));
    changes
}

/// Replaces the whitespace `run` between two elements with `text`.
fn format_gap(factory: &RsPsiFactory, run: impl Iterator<Item = Slot>, text: &str) -> Vec<Change> {
    let mut changes = Vec::new();
    let mut replaced = false;
    for slot in run {
        if slot.is_new {
            continue;
        }
        if replaced {
            changes.push(Change::Delete(slot.element));
        } else if slot.element.text() == text {
            changes.push(Change::Keep(slot.element));
            replaced = true;
        } else {
            changes.push(Change::Replace(
                slot.element,
                factory.create_whitespace(text).into(),
            ));
            replaced = true;
        }
    }
    if !replaced {
        changes.push(Change::Insert(factory.create_whitespace(text).into()));
    }
    changes
}

fn apply_changes(editor: &mut SyntaxEditor, changes: Vec<Change>) {
    let mut pending: Vec<SyntaxElement> = Vec::new();
    let mut last_existing: Option<SyntaxElement> = None;
    for change in changes {
        let existing = match change {
            Change::Insert(element) => {
                pending.push(element);
                continue;
            }
            Change::Keep(element) => element,
            Change::Replace(element, new) => {
                flush_before(editor, &element, &mut pending);
                editor.replace(element.clone(), new);
                last_existing = Some(element);
                continue;
            }
            Change::Delete(element) => {
                flush_before(editor, &element, &mut pending);
                editor.delete(element.clone());
                last_existing = Some(element);
                continue;
            }
        };
        flush_before(editor, &existing, &mut pending);
        last_existing = Some(existing);
    }
    if let Some(last) = last_existing
        && !pending.is_empty()
    {
        editor.insert_all_after(last, pending);
    }
}

fn flush_before(
    editor: &mut SyntaxEditor,
    anchor: &SyntaxElement,
    pending: &mut Vec<SyntaxElement>,
) {
    if !pending.is_empty() {
        editor.insert_all_before(anchor.clone(), std::mem::take(pending));
    }
}

pub struct MembersGenerator {
    factory: RsPsiFactory,
    trait_: BoundElement<PsiNode<RsTraitItem>>,
    renderer: ImportingPsiRenderer,
}

impl MembersGenerator {
    pub fn new(
        db: &RoverDb,
        factory: RsPsiFactory,
        impl_: &PsiNode<RsImplItem>,
        trait_: BoundElement<PsiNode<RsTraitItem>>,
    ) -> MembersGenerator {
        let trait_path = impl_
            .trait_ref(db)
            .and_then(|it| it.path(db))
            .expect("invariant: the impl of a trait has a trait path");
        let members = impl_
            .members(db)
            .expect("invariant: the impl of a trait has members");
        let renderer = ImportingPsiRenderer::new(
            db,
            PsiRenderingOptions {
                short_paths: false,
                ..PsiRenderingOptions::default()
            },
            vec![path_psi_subst(
                db,
                &trait_path,
                &AnyRsElement::from(trait_.element.clone()),
                None,
            )],
            AnyRsElement::from(members),
        );
        MembersGenerator {
            factory,
            trait_,
            renderer,
        }
    }

    pub fn items_to_import(&self) -> Ref<'_, [ImportCandidate]> {
        self.renderer.items_to_import()
    }

    pub fn create_trait_members(&self, db: &RoverDb, members: &[AnyRsAbstractable]) -> RsMembers {
        let body = members
            .iter()
            .map(|it| format!("    {}", self.render_abstractable(db, it)))
            .collect::<Vec<_>>()
            .join("\n");
        self.factory.create_members(&body)
    }

    pub fn render_abstractable(&self, db: &RoverDb, element: &AnyRsAbstractable) -> String {
        match element {
            AnyRsAbstractable::Constant(constant) => {
                let type_reference = constant.type_reference(db);
                let ty = type_reference
                    .as_ref()
                    .map(|it| it.norm_type(db).substitute(&self.trait_.subst))
                    .unwrap_or_else(Ty::unknown);
                let initial_value = match constant.containing_mod(db) {
                    Some(mod_) => RsDefaultValueBuilder::new(
                        db,
                        constant.known_items(db),
                        mod_,
                        self.factory,
                        true,
                    )
                    .build_for(&ty, &FxHashMap::default())
                    .syntax()
                    .text(),
                    None => "()".to_owned(),
                };
                let type_text = type_reference.map_or_else(
                    || "_".to_owned(),
                    |it| self.renderer.render_type_reference(db, &it),
                );
                format!(
                    "const {}: {type_text} = {initial_value};",
                    constant.name_like_element(db).text()
                )
            }
            AnyRsAbstractable::TypeAlias(alias) => {
                format!(
                    "{} = ();",
                    self.renderer.render_type_alias_signature(db, alias, false)
                )
            }
            AnyRsAbstractable::Function(function) => {
                format!(
                    "{} {FUNCTION_BODY}",
                    self.renderer.render_function_signature(db, function)
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rover_syntax::ast_traits::AstNode;
    use rover_syntax::generated::SyntaxKind;
    use rover_syntax::red::{SyntaxElement, SyntaxNode};
    use rover_syntax::syntax_editor::SyntaxEditor;

    use super::*;

    fn insert(
        text: &str,
        existing_positions: &[isize],
        new_members: &[(&str, isize)],
        indent: &str,
    ) -> String {
        let factory = RsPsiFactory::new();
        let impl_item = factory.try_create_impl_item(text).unwrap();
        let members: SyntaxNode = impl_item
            .syntax()
            .children()
            .find(|it| it.kind() == SyntaxKind::MEMBERS.raw())
            .unwrap();
        let lbrace = members
            .children_with_tokens()
            .find_map(|it| {
                it.into_token()
                    .filter(|it| it.kind() == SyntaxKind::LBRACE.raw())
            })
            .unwrap();
        let mut existing: Vec<PlacedMember> = members
            .children()
            .filter(|it| is_member_or_macro_call(it.kind()))
            .zip(existing_positions)
            .map(|(it, &pos_in_trait)| PlacedMember {
                anchor: SyntaxElement::from(it),
                pos_in_trait,
            })
            .collect();
        let in_order = existing
            .windows(2)
            .all(|pair| pair[0].pos_in_trait <= pair[1].pos_in_trait);
        let mut layout: Vec<Slot> = members
            .children_with_tokens()
            .map(|element| Slot {
                element,
                is_new: false,
            })
            .collect();
        let new_members: Vec<(SyntaxNode, isize)> = new_members
            .iter()
            .map(|&(text, pos)| {
                let template = factory.create_members(&format!("    {text}"));
                (template.syntax().children().next().unwrap(), pos)
            })
            .collect();
        place_new_members(
            &factory,
            &mut layout,
            &mut existing,
            &lbrace,
            in_order,
            &new_members,
        );
        let member_indent = format!("{indent}{FORMATTER_INDENT}");
        let changes = format_layout(&factory, layout, indent, &member_indent);
        let mut editor = SyntaxEditor::new(members);
        apply_changes(&mut editor, changes);
        editor.finish().unwrap().new_root.text()
    }

    #[test]
    fn inserts_into_empty_impl() {
        assert_eq!(
            insert(
                "impl T for S {}",
                &[],
                &[("fn f() {\n        todo!()\n    }", 0)],
                ""
            ),
            "impl T for S {\n    fn f() {\n        todo!()\n    }\n}"
        );
        assert_eq!(
            insert(
                "impl T for S { }",
                &[],
                &[("type A = ();", 0), ("fn f() {}", 1)],
                ""
            ),
            "impl T for S {\n    type A = ();\n\n    fn f() {}\n}"
        );
    }

    #[test]
    fn keeps_single_line_impl_on_one_line() {
        assert_eq!(
            insert("impl T for S {}", &[], &[("fn f() {}", 0)], ""),
            "impl T for S { fn f() {} }"
        );
        assert_eq!(
            insert("impl T for S { }", &[], &[("type A = ();", 0)], ""),
            "impl T for S { type A = (); }"
        );
    }

    #[test]
    fn separates_functions_with_empty_lines() {
        assert_eq!(
            insert(
                "impl T for S {\n    fn a() {}\n}",
                &[0],
                &[("fn b() {}", 1), ("fn c() {}", 2)],
                ""
            ),
            "impl T for S {\n    fn a() {}\n\n    fn b() {}\n\n    fn c() {}\n}"
        );
    }

    #[test]
    fn keeps_consecutive_non_functions_together() {
        assert_eq!(
            insert(
                "impl T for S {\n    const A: u8 = 0;\n}",
                &[0],
                &[("const B: u8 = 1;", 1)],
                ""
            ),
            "impl T for S {\n    const A: u8 = 0;\n    const B: u8 = 1;\n}"
        );
    }

    #[test]
    fn inserts_in_trait_order() {
        assert_eq!(
            insert(
                "impl T for S {\n    fn a() {}\n\n    fn c() {}\n}",
                &[0, 2],
                &[("fn b() {}", 1)],
                ""
            ),
            "impl T for S {\n    fn a() {}\n\n    fn b() {}\n\n    fn c() {}\n}"
        );
        assert_eq!(
            insert(
                "impl T for S {\n    fn a() {}\n}",
                &[1],
                &[("fn b() {}", 0)],
                ""
            ),
            "impl T for S {\n    fn b() {}\n\n    fn a() {}\n}"
        );
    }

    #[test]
    fn appends_the_first_member_when_existing_members_are_unordered() {
        assert_eq!(
            insert(
                "impl T for S {\n    fn b() {}\n\n    fn a() {}\n}",
                &[1, 0],
                &[("fn c() {}", 2)],
                ""
            ),
            "impl T for S {\n    fn b() {}\n\n    fn a() {}\n\n    fn c() {}\n}"
        );
    }

    #[test]
    fn indents_nested_impls() {
        assert_eq!(
            insert(
                "impl T for S {}",
                &[],
                &[("fn f() {}", 0), ("fn g() {}", 1)],
                "    "
            ),
            "impl T for S {\n        fn f() {}\n\n        fn g() {}\n    }"
        );
        assert_eq!(
            insert(
                "impl T for S {\n        fn a() {}\n    }",
                &[0],
                &[("fn b() {}", 1)],
                "    "
            ),
            "impl T for S {\n        fn a() {}\n\n        fn b() {}\n    }"
        );
    }
}
