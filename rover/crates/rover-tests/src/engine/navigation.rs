//! Navigation actions: finding the element at the caret the way `TargetElementUtil` does with
//! the Rust target element evaluator, and moving the caret to navigation targets.

use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::macros::{RsExpandedElementPsiElementExt, name_identifier};
use rover_core::presentation::utils::get_presentation;
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{
    AnyRsAbstractable, RsAbstractableExt, RsAbstractableOwner, RsNamedElement, RsReferenceElement,
};
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_ide::framework::{Editor, find_element_at};
use rover_ide::navigation::goto::{
    GotoSuperAction, RsGoToDeclarationRunningService, RsGotoSuperHandler, RsImplsSearch,
    RsTargetElementEvaluator, RsTypeDeclarationProvider,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsImplItem;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_test_harness::hooks::{HookError, HookResult};
use rover_toml::toml::CargoTomlGotoSuperHandler;

use super::resolve::adjust_offset;

/// `TargetElementUtil.REFERENCED_ELEMENT_ACCEPTED`.
const REFERENCED_ELEMENT_ACCEPTED: u32 = 0x01;

/// `GotoTypeDeclarationAction`: moves the caret to the declaration of the type of the symbol at
/// the caret when there is exactly one.
pub fn goto_type_declaration(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    editor
        .commit(db)
        .map_err(|error| HookError::Failed(format!("cannot commit the editor: {error}")))?;
    let Some(root) = db.rust_syntax(editor.file_id()) else {
        return Ok(());
    };
    let declarations = find_symbol_types(db, &root, editor.text(), editor.caret_offset());
    navigate_to_single_target(db, editor, &declarations)
}

/// `GotoDeclarationAction`: moves the caret to the declaration of the symbol referenced at the
/// caret when there is exactly one. Declarations at the caret show their usages instead, which
/// leaves the caret where it is.
pub fn goto_declaration(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    editor
        .commit(db)
        .map_err(|error| HookError::Failed(format!("cannot commit the editor: {error}")))?;
    let Some(root) = db.rust_syntax(editor.file_id()) else {
        return Ok(());
    };
    let service = RsGoToDeclarationRunningService::get_instance(db);
    let targets = {
        let _running = service.go_to_declaration_action();
        referenced_targets(db, &root, editor.text(), editor.caret_offset())
    };
    navigate_to_single_target(db, editor, &targets)
}

/// `CodeInsightActions.GOTO_SUPER`: moves the caret to the super item when there is exactly one,
/// using the handler of the language of the open file. A target in another file is opened in
/// the editor, which becomes the selected one. Several targets show a popup, which leaves the
/// caret where it is.
pub fn goto_super(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    editor
        .commit(db)
        .map_err(|error| HookError::Failed(format!("cannot commit the editor: {error}")))?;
    let file_id = editor.file_id();
    let action = if RsGotoSuperHandler.is_valid_for(db, file_id) {
        RsGotoSuperHandler.invoke(db, editor)
    } else if CargoTomlGotoSuperHandler.is_valid_for(db, file_id) {
        CargoTomlGotoSuperHandler.invoke(db, editor)
    } else {
        return Ok(());
    };
    let GotoSuperAction::Navigate(target) = action else {
        return Ok(());
    };
    if target.file_id != file_id {
        *editor = Editor::for_file(db, target.file_id).ok_or_else(|| {
            HookError::Failed(format!("cannot open {:?} in an editor", target.file_id))
        })?;
    }
    let range = target.focus_range.unwrap_or(target.full_range);
    editor.move_caret_to_offset(range.start());
    Ok(())
}

/// `GotoImplementationAction`: moves the caret to the implementation of the element at the
/// caret when `GotoImplementationHandler` finds a single target. The handler only searches for
/// the first implementation; on a reference, the referenced element itself is a target too.
pub fn goto_implementation(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    let targets = implementation_targets(db, editor, true)?;
    navigate_to_single_target(db, editor, &targets)
}

/// `CodeInsightTestUtil.gotoImplementation`: the targets of `GotoImplementationHandler` after
/// its background search added all implementations to the first one, rendered the way
/// `GotoTargetHandler.computePresentation` does with `RsGotoTargetRendererProvider`.
pub fn goto_implementation_targets(db: &RoverDb, editor: &mut Editor) -> HookResult<Vec<String>> {
    let targets = implementation_targets(db, editor, false)?;
    let has_different_names = has_different_names(db, &targets);
    Ok(targets
        .iter()
        .map(|target| goto_target_text(db, target, has_different_names))
        .collect())
}

/// The targets of `GotoImplementationHandler` at the caret: the implementations found by
/// `FirstImplementationsSearcher`, followed by the other ones unless `first_only`. On a
/// reference, the referenced element comes first.
fn implementation_targets(
    db: &RoverDb,
    editor: &mut Editor,
    first_only: bool,
) -> HookResult<Vec<AnyRsElement>> {
    editor
        .commit(db)
        .map_err(|error| HookError::Failed(format!("cannot commit the editor: {error}")))?;
    let Some(root) = db.rust_syntax(editor.file_id()) else {
        return Ok(Vec::new());
    };
    let text = editor.text();
    let offset = editor.caret_offset();
    let flags = REFERENCED_ELEMENT_ACCEPTED | RsTargetElementEvaluator::ELEMENT_NAME_ACCEPTED;
    let Some(source) = find_target_element(db, &root, text, offset, flags) else {
        return Ok(Vec::new());
    };
    let on_reference = find_target_element(
        db,
        &root,
        text,
        offset,
        RsTargetElementEvaluator::ELEMENT_NAME_ACCEPTED,
    )
    .is_none();
    let mut implementations = Vec::new();
    RsImplsSearch.process_query(db, &source, &mut |implementation| {
        implementations.push(implementation);
        !first_only
    });
    let mut targets = Vec::new();
    if on_reference {
        targets.push(source);
    }
    for implementation in implementations {
        if !targets.contains(&implementation) {
            targets.push(implementation);
        }
    }
    Ok(targets)
}

/// `GotoTargetHandler.GotoData.hasDifferentNames`: whether the named elements among `targets`
/// have more than one name.
fn has_different_names(db: &RoverDb, targets: &[AnyRsElement]) -> bool {
    let mut names = Vec::new();
    for target in targets {
        if let Some(named) = AnyRsNamedElement::from_psi_node(target.psi()) {
            let name = named.name(db);
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names.len() > 1
}

/// `GotoTargetHandler.GotoData.getComparingObject` of the presentation of `target`: its
/// presentable and container texts joined by a space. Rust impls, and items of impls and traits
/// when all targets have the same name, are rendered by `RsGoToImplRenderer` as their impl or
/// trait. The location text of the module renderer is absent for files of the test project.
fn goto_target_text(db: &RoverDb, target: &AnyRsElement, has_different_names: bool) -> String {
    let psi = target.psi();
    let rendered = if psi.kind() == SyntaxKind::IMPL_ITEM || has_different_names {
        psi
    } else {
        match AnyRsAbstractable::from_psi_node(psi.clone()).map(|it| it.owner(db)) {
            Some(RsAbstractableOwner::Impl { impl_, .. }) => impl_.psi(),
            Some(RsAbstractableOwner::Trait(trait_)) => trait_.psi(),
            _ => psi,
        }
    };
    let (presentable_text, container_text) = symbol_presentation(db, &rendered);
    match container_text {
        Some(container) => format!("{presentable_text} {}", strip_container_parens(&container)),
        None => presentable_text,
    }
}

/// `SymbolPresentationUtil.getSymbolPresentableText` and `getSymbolContainerText`: the texts of
/// the `ItemPresentation` of navigation items, else the text of `element`.
fn symbol_presentation(db: &RoverDb, element: &PsiNode<RsNode>) -> (String, Option<String>) {
    if AnyRsNamedElement::can_cast(element.raw_kind()) || element.kind() == SyntaxKind::IMPL_ITEM {
        let presentation = get_presentation(db, element);
        return (
            presentation.presentable_text.unwrap_or_default(),
            presentation.location_string,
        );
    }
    (element.syntax(db).text().to_string(), None)
}

/// `PsiElementListCellRenderer.CONTAINER_PATTERN`: the container text without the `(in ...)` or
/// `(...)` around it.
fn strip_container_parens(text: &str) -> &str {
    let inner = text
        .strip_prefix("(in ")
        .or_else(|| text.strip_prefix('('))
        .unwrap_or(text);
    let inner = inner.strip_suffix(')').unwrap_or(inner);
    if inner.contains(')') { text } else { inner }
}

/// Moves the caret to the navigation offset of the only element of `targets`, if any.
fn navigate_to_single_target(
    db: &RoverDb,
    editor: &mut Editor,
    targets: &[AnyRsElement],
) -> HookResult<()> {
    let [target] = targets else {
        return Ok(());
    };
    let Some((file_id, offset)) = navigation_offset(db, target) else {
        return Ok(());
    };
    if file_id != editor.file_id() {
        return Err(HookError::Unsupported(
            "navigation to another file than the one in the editor".to_owned(),
        ));
    }
    editor.move_caret_to_offset(offset);
    Ok(())
}

/// The targets of the reference at `offset` the way `declaredReferencedData` computes them
/// with `fromTargetEvaluator`: the target element, or the navigatable resolve results of the
/// reference. A reference to the element declared at `offset` is a declaration, not a
/// reference, so it has no targets.
fn referenced_targets(
    db: &RoverDb,
    root: &SyntaxNode,
    text: &str,
    offset: TextSize,
) -> Vec<AnyRsElement> {
    let reference = find_reference(db, root, text, offset);
    let targets = match find_target_element(db, root, text, offset, REFERENCED_ELEMENT_ACCEPTED) {
        Some(target) => vec![target],
        None => match &reference {
            Some(reference) => reference.multi_resolve(db),
            None => return Vec::new(),
        },
    };
    if let [target] = targets.as_slice()
        && named_element_around(db, root, offset).as_ref() == Some(target)
    {
        return Vec::new();
    }
    targets
}

/// `namedElement` of `declaredReferencedData`: the element named by one of the leaves around
/// `offset`.
fn named_element_around(db: &RoverDb, root: &SyntaxNode, offset: TextSize) -> Option<AnyRsElement> {
    let at_offset = find_element_at(root, offset);
    let before_offset = offset
        .checked_sub(TextSize::from(1))
        .and_then(|before| find_element_at(root, before))
        .filter(|leaf| at_offset.as_ref() != Some(leaf));
    at_offset
        .into_iter()
        .chain(before_offset)
        .find_map(|leaf| named_element(db, &leaf))
}

/// `GotoTypeDeclarationAction.findSymbolTypes`: the type declarations of the target element at
/// `offset`, or of the elements the reference at `offset` resolves to.
fn find_symbol_types(
    db: &RoverDb,
    root: &SyntaxNode,
    text: &str,
    offset: TextSize,
) -> Vec<AnyRsElement> {
    let flags = REFERENCED_ELEMENT_ACCEPTED | RsTargetElementEvaluator::ELEMENT_NAME_ACCEPTED;
    if let Some(target) = find_target_element(db, root, text, offset, flags) {
        return RsTypeDeclarationProvider
            .get_symbol_type_declarations(db, &target)
            .unwrap_or_default();
    }
    let Some(reference) = find_reference(db, root, text, offset) else {
        return Vec::new();
    };
    let mut types: Vec<AnyRsElement> = Vec::new();
    for element in reference.multi_resolve(db) {
        for declaration in RsTypeDeclarationProvider
            .get_symbol_type_declarations(db, &element)
            .unwrap_or_default()
        {
            if !types.contains(&declaration) {
                types.push(declaration);
            }
        }
    }
    types
}

/// `TargetElementUtilBase.findTargetElement(editor, flags, offset)`.
fn find_target_element(
    db: &RoverDb,
    root: &SyntaxNode,
    text: &str,
    offset: TextSize,
    flags: u32,
) -> Option<AnyRsElement> {
    let adjusted = adjust_offset(text, offset);
    let element = find_element_at(root, adjusted);
    if flags & REFERENCED_ELEMENT_ACCEPTED != 0
        && let Some(reference) = find_reference(db, root, text, offset)
        && let Some(referenced) = RsTargetElementEvaluator
            .get_element_by_reference(db, reference.as_ref(), flags)
            .or_else(|| reference.resolve(db))
    {
        return Some(referenced);
    }
    if flags & RsTargetElementEvaluator::ELEMENT_NAME_ACCEPTED != 0 {
        return named_element(db, &element?);
    }
    None
}

/// `TargetElementUtilBase.findReference`: the innermost reference at the adjusted `offset`, if
/// its range contains `offset` itself.
fn find_reference(
    db: &RoverDb,
    root: &SyntaxNode,
    text: &str,
    offset: TextSize,
) -> Option<Box<dyn RsReference>> {
    let adjusted = adjust_offset(text, offset);
    let token = find_element_at(root, adjusted)?;
    let (reference, element_start) = token.parent_ancestors().find_map(|node| {
        let element = PsiNode::new(RsNode::from(node.clone()));
        if !element.is_reference_element() {
            return None;
        }
        let reference = element.reference(db)?;
        let start = node.text_range().start();
        let range = reference.range_in_element(db) + start;
        range
            .contains_inclusive(adjusted)
            .then_some((reference, start))
    })?;
    let range = reference.range_in_element(db) + element_start;
    range.contains_inclusive(offset).then_some(reference)
}

/// `TargetElementUtilBase.getNamedElement`: the named element `token` is the name identifier
/// of.
pub(crate) fn named_element(db: &RoverDb, token: &SyntaxToken) -> Option<AnyRsElement> {
    if let Some(element) = RsTargetElementEvaluator.get_named_element(db, token) {
        return Some(element);
    }
    let parent = token
        .parent_ancestors()
        .map(|node| PsiNode::new(RsNode::from(node)))
        .find(|node| AnyRsNamedElement::can_cast(node.raw_kind()))?;
    (parent.kind() != SyntaxKind::FILE && text_offset(db, &parent) == token.text_range().start())
        .then(|| AnyRsElement::from_psi_node(parent))
        .flatten()
}

/// `PsiElement.getTextOffset`: the start of the name identifier, or of the element if it has
/// none. Impls start at their type, or at the `impl` keyword if they have none.
fn text_offset(db: &RoverDb, element: &PsiNode<RsNode>) -> TextSize {
    if let Some(impl_item) = element.cast::<RsImplItem>() {
        let impl_item = impl_item.syntax_node(db);
        let start = match impl_item.type_reference() {
            Some(type_reference) => type_reference.syntax().text_range().start(),
            None => impl_item.impl_().map_or_else(
                || element.text_range().start(),
                |keyword| keyword.text_range().start(),
            ),
        };
        return start;
    }
    name_identifier(db, element).map_or_else(
        || element.text_range().start(),
        |identifier| identifier.text_range().start(),
    )
}

/// Where navigating to `element` puts the caret: the text offset of its navigation element,
/// which is inside the macro call for elements expanded from macros.
fn navigation_offset(db: &RoverDb, element: &AnyRsElement) -> Option<(FileId, TextSize)> {
    let psi = element.psi();
    match psi.find_navigation_target_if_macro_expansion(db) {
        Some(SyntaxElement::Node(node)) => Some((node.file_id()?, node.text_range().start())),
        Some(SyntaxElement::Token(token)) => Some((token.file_id()?, token.text_range().start())),
        None => Some((psi.file_id()?, text_offset(db, &psi))),
    }
}
