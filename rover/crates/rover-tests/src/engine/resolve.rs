//! Name resolution: `findElementWithDataAndOffsetInEditor<RsReferenceElement>` followed by
//! `reference.resolve()`/`multiResolve()`, and the `//X` targets of resolve tests.

use rover_base::ids::FileId;
use rover_base::stdext::UtilsStrExt;
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_core::injected::injected_files;
use rover_core::macros::rs_expanded_element::RsExpandedElementSyntaxTokenExt;
use rover_core::presentation::{
    ElementDescriptionLocation, RsDescriptionProvider, get_presentation,
};
use rover_core::psi::attr_cache::AttrCache;
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{PsiElementExt, RsElementExt, RsReferenceElement};
use rover_core::resolve::ref_::{
    RsFormatCaptureReference, RsLitExprReference, RsLitExprReferenceContributor, RsReference,
};
use rover_db::files::FileKind;
use rover_db::index::SourceRootKind;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_ide::framework::{Editor, find_element_at};
use rover_ide::navigation::goto::rs_target_element_evaluator::RsTargetElementEvaluator;
use rover_ide::search::{
    FindUsagesUi, RsFindUsagesHandler, RsFindUsagesHandlerFactory, RsFindUsagesProvider,
    RsUsageTypeProvider,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsLitExpr;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::toml_syntax::TomlKeySegment;
use rover_test_harness::hooks::{
    FoundUsage, HookError, HookResult, MultiResolveVariant, MultiResolvedReference,
    ReferenceElement, ResolveOutcome, ResolvedElement, UsageViewContent,
};
use rover_toml::resolve::{
    CargoTomlReference, CargoTomlReferenceContributor, RsCargoTomlIntegrationReferenceContributor,
};
use rover_toml::search::{CargoTomlFindUsagesHandlerFactory, CargoTomlUsageTypeProvider};

use super::navigation::named_element;

/// The syntax tree of a Rust file.
pub fn rust_root(db: &RoverDb, file: FileId) -> HookResult<SyntaxNode> {
    db.rust_syntax(file)
        .ok_or_else(|| HookError::Failed(format!("{file:?} is not a Rust file")))
}

/// The innermost node containing `offset` and accepted by `accept`, like
/// `PsiTreeUtil.getParentOfType(file.findElementAt(offset), T::class, false)`.
pub fn innermost_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    accept: impl Fn(&PsiNode<RsNode>) -> bool,
) -> HookResult<Option<PsiNode<RsNode>>> {
    let root = rust_root(db, file)?;
    let Some(token) = find_element_at(&root, offset) else {
        return Ok(None);
    };
    Ok(innermost_around(&token, accept))
}

fn innermost_around(
    token: &SyntaxToken,
    accept: impl Fn(&PsiNode<RsNode>) -> bool,
) -> Option<PsiNode<RsNode>> {
    token
        .parent_ancestors()
        .map(|node| PsiNode::new(RsNode::from(node)))
        .find(|node| accept(node))
}

/// The element at a marker, `findElementsWithDataAndOffsetInEditor`: like [`innermost_at`],
/// but with `follow_macro_expansions`, the innermost accepted element around the single token
/// the token at `offset` expands to comes first, and without an accepted element in the file
/// itself, the one in the file injected at `offset` is looked up.
pub fn element_at_marker(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    follow_macro_expansions: bool,
    accept: impl Fn(&PsiNode<RsNode>) -> bool,
) -> HookResult<Option<PsiNode<RsNode>>> {
    let root = rust_root(db, file)?;
    let Some(token) = find_element_at(&root, offset) else {
        return Ok(None);
    };
    if follow_macro_expansions {
        let expanded = token
            .find_expansion_elements(db, &AttrCache::NoCache)
            .and_then(|it| <[SyntaxToken; 1]>::try_from(it).ok())
            .and_then(|[expanded]| innermost_around(&expanded, &accept));
        if expanded.is_some() {
            return Ok(expanded);
        }
    }
    if let Some(element) = innermost_around(&token, &accept) {
        return Ok(Some(element));
    }
    Ok(find_injected_element_at(db, &root, offset)
        .and_then(|injected| innermost_around(&injected, accept)))
}

/// `InjectedLanguageManager.findInjectedElementAt(file, offset)`: the leaf of the file injected
/// into the host file with the tree `root` shown at `offset` of the host.
fn find_injected_element_at(
    db: &RoverDb,
    root: &SyntaxNode,
    offset: TextSize,
) -> Option<SyntaxToken> {
    injected_files(db, root).into_iter().find_map(|injected| {
        let offset = injected.host_to_injected(offset)?;
        find_element_at(injected.root(), offset)
    })
}

/// The syntax kind of a PSI class like `RsMethodCall`.
pub(crate) fn kind_of_psi_class(psi_class: &str) -> Option<SyntaxKind> {
    let name = psi_class.strip_prefix("Rs")?;
    let mut kind_name = String::with_capacity(name.len() + 4);
    for (index, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && index > 0 {
            kind_name.push('_');
        }
        kind_name.push(c.to_ascii_uppercase());
    }
    (0..)
        .map_while(SyntaxKind::from_u16)
        .find(|it| !it.is_token() && it.debug_name() == kind_name)
}

/// Whether a node is an instance of the PSI class `psi_class`, e.g. `RsFunction` or `RsMod`.
pub(crate) fn psi_class_matcher(
    psi_class: &str,
) -> HookResult<impl Fn(&PsiNode<RsNode>) -> bool + use<>> {
    let kinds =
        match psi_class {
            "RsFile" => vec![SyntaxKind::FILE],
            "RsMod" => vec![SyntaxKind::FILE, SyntaxKind::MOD_ITEM],
            "RsDocCodeFence" => vec![SyntaxKind::DOC_CODE_FENCE],
            "RsFieldDecl" => vec![SyntaxKind::NAMED_FIELD_DECL, SyntaxKind::TUPLE_FIELD_DECL],
            _ => vec![kind_of_psi_class(psi_class).ok_or_else(|| {
                HookError::Unsupported(format!("unknown PSI class `{psi_class}`"))
            })?],
        };
    Ok(move |node: &PsiNode<RsNode>| kinds.contains(&node.kind()))
}

fn resolved_element(db: &RoverDb, element: &AnyRsElement) -> ResolvedElement {
    let file = element
        .contextual_file(db)
        .and_then(|it| it.rs_file_skipping_code_fragments(db))
        .and_then(|it| it.path(db))
        .unwrap_or_else(|| VfsPath::new_memory("/<unknown>"));
    let psi = element.psi();
    let text = match psi.file_id() {
        Some(file_id) if !db.is_ast_loaded(file_id) => format!("{:?}", psi.kind()),
        _ => psi.text(db),
    };
    ResolvedElement {
        key: Some(element.node_key()),
        file,
        package: element
            .containing_cargo_package(db)
            .map(|it| format!("{} {}", it.name(), it.version())),
        text,
    }
}

fn resolve_reference(db: &RoverDb, element: &PsiNode<RsNode>) -> ResolveOutcome {
    let Some(reference) = element.reference(db) else {
        return ResolveOutcome::NoReference;
    };
    if let Some(resolved) = reference.resolve(db) {
        return ResolveOutcome::Resolved(resolved_element(db, &resolved));
    }
    let variants = reference.multi_resolve(db);
    match variants.as_slice() {
        [] => ResolveOutcome::Unresolved,
        _ => {
            ResolveOutcome::Ambiguous(variants.iter().map(|it| resolved_element(db, it)).collect())
        }
    }
}

fn outcome_of(mut variants: Vec<ResolvedElement>) -> ResolveOutcome {
    match variants.len() {
        0 => ResolveOutcome::Unresolved,
        1 => ResolveOutcome::Resolved(variants.remove(0)),
        _ => ResolveOutcome::Ambiguous(variants),
    }
}

/// A TOML key segment as a resolve target in the file it is written in.
fn resolved_key_segment(db: &RoverDb, segment: &TomlKeySegment) -> ResolvedElement {
    let syntax = segment.syntax();
    ResolvedElement {
        key: Some(syntax.node_key()),
        file: syntax
            .file_id()
            .and_then(|it| db.file_path(it))
            .unwrap_or_else(|| VfsPath::new_memory("/<unknown>")),
        package: None,
        text: syntax.text(),
    }
}

/// A file or a directory as a resolve target, `PsiFileSystemItem`.
fn resolved_file_system_item(path: VfsPath) -> ResolvedElement {
    ResolvedElement {
        key: None,
        text: path.to_string(),
        file: path,
        package: None,
    }
}

/// `findReferenceAt(offset)` of the references contributed to the TOML elements around
/// `token`, resolved like `resolve()` and `multiResolve()`.
fn resolve_toml_reference(db: &RoverDb, token: &SyntaxToken, offset: TextSize) -> ResolveOutcome {
    let reference = token.parent_ancestors().find_map(|node| {
        let start = node.text_range().start();
        CargoTomlReferenceContributor::get_references(db, &node)
            .into_iter()
            .find(|it| (it.range_in_element() + start).contains_inclusive(offset))
    });
    let Some(reference) = reference else {
        return ResolveOutcome::NoReference;
    };
    let variants = match reference {
        CargoTomlReference::Dependency(it) => it
            .resolve(db)
            .and_then(|it| it.path(db))
            .map(resolved_file_system_item)
            .into_iter()
            .collect(),
        CargoTomlReference::File(it) => it
            .multi_resolve(db)
            .into_iter()
            .map(resolved_file_system_item)
            .collect(),
        CargoTomlReference::FeatureDependency(it) => it
            .multi_resolve(db)
            .iter()
            .map(|it| resolved_key_segment(db, it))
            .collect(),
        CargoTomlReference::DependencyFeature(it) => it
            .multi_resolve(db)
            .iter()
            .map(|it| resolved_key_segment(db, it))
            .collect(),
        CargoTomlReference::Workspace(it) => it
            .resolve(db)
            .iter()
            .map(|it| resolved_key_segment(db, it))
            .collect(),
    };
    outcome_of(variants)
}

/// The references contributed to the Rust elements around `token` up to `limit` (exclusive):
/// the file references of string literals (`RsLitExprReferenceContributor`) and the references
/// of `RsCargoTomlIntegrationReferenceContributor`, like `findReferenceAt(offset)`; `None` if
/// none contains `offset`.
fn resolve_contributed_reference(
    db: &RoverDb,
    token: &SyntaxToken,
    offset: TextSize,
    limit: Option<&SyntaxNode>,
) -> Option<ResolveOutcome> {
    token
        .parent_ancestors()
        .take_while(|node| Some(node) != limit)
        .find_map(|node| {
            let start = node.text_range().start();
            let contains = |range: TextRange| (range + start).contains_inclusive(offset);
            let literal = PsiNode::new(RsNode::from(node.clone())).cast::<RsLitExpr>();
            let file_reference = literal.into_iter().find_map(|literal| {
                RsLitExprReferenceContributor::get_references(db, &literal)
                    .into_iter()
                    .find_map(|it| match it {
                        RsLitExprReference::File(it) if contains(it.range_in_element) => Some(it),
                        _ => None,
                    })
            });
            if let Some(reference) = file_reference {
                let variants = reference
                    .multi_resolve(db)
                    .into_iter()
                    .map(resolved_file_system_item)
                    .collect();
                return Some(outcome_of(variants));
            }
            let reference = RsCargoTomlIntegrationReferenceContributor::get_references(db, &node)
                .into_iter()
                .find(|it| contains(it.range_in_element(db)))?;
            let variants = reference
                .multi_resolve(db)
                .iter()
                .map(|it| resolved_key_segment(db, it))
                .collect();
            Some(outcome_of(variants))
        })
}

pub fn resolve_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    follow_macro_expansions: bool,
) -> HookResult<ResolveOutcome> {
    if let Some(toml) = db.parse_toml_file(file) {
        return Ok(find_element_at(toml.syntax(), offset)
            .map_or(ResolveOutcome::NoReference, |token| {
                resolve_toml_reference(db, &token, offset)
            }));
    }
    let element = element_at_marker(db, file, offset, follow_macro_expansions, |it| {
        it.is_reference_element()
    })?;
    if let Some(token) = find_element_at(&rust_root(db, file)?, offset) {
        if let Some(capture) = RsFormatCaptureReference::at_offset(db, &token, offset) {
            let variants = capture
                .multi_resolve(db)
                .iter()
                .map(|it| resolved_element(db, it))
                .collect();
            return Ok(outcome_of(variants));
        }
        let limit = element.as_ref().map(|it| it.syntax(db));
        if let Some(outcome) = resolve_contributed_reference(db, &token, offset, limit.as_ref()) {
            return Ok(outcome);
        }
    }
    let Some(element) = element else {
        return Ok(ResolveOutcome::NoReference);
    };
    Ok(resolve_reference(db, &element))
}

pub fn resolve_reference_of(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    psi_class: &str,
    follow_macro_expansions: bool,
) -> HookResult<Option<ReferenceElement>> {
    let kind = kind_of_psi_class(psi_class)
        .ok_or_else(|| HookError::Unsupported(format!("unknown PSI class `{psi_class}`")))?;
    let element = element_at_marker(db, file, offset, follow_macro_expansions, |it| {
        it.kind() == kind
    })?;
    Ok(element.map(|element| ReferenceElement {
        text: element.text(db),
        resolved: resolve_reference(db, &element),
    }))
}

/// The reference element at `offset` with the variants of `reference.multiResolve()` and
/// whether `reference.isReferenceTo` holds for each of them.
pub fn multi_resolve_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    follow_macro_expansions: bool,
) -> HookResult<Option<MultiResolvedReference>> {
    let element = element_at_marker(db, file, offset, follow_macro_expansions, |it| {
        it.is_reference_element()
    })?;
    Ok(element.map(|element| {
        let variants = element.reference(db).map(|reference| {
            reference
                .multi_resolve(db)
                .iter()
                .map(|it| MultiResolveVariant {
                    element: resolved_element(db, it),
                    is_reference_to: reference.is_reference_to(db, it),
                })
                .collect()
        });
        MultiResolvedReference {
            text: element.text(db),
            variants,
        }
    }))
}

pub fn named_element_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    follow_macro_expansions: bool,
) -> HookResult<Option<NodeKey>> {
    if let Some(toml) = db.parse_toml_file(file) {
        return Ok(find_element_at(toml.syntax(), offset).and_then(|token| {
            token
                .parent_ancestors()
                .find_map(TomlKeySegment::cast)
                .map(|it| it.syntax().node_key())
        }));
    }
    let element = element_at_marker(db, file, offset, follow_macro_expansions, |it| {
        AnyRsNamedElement::can_cast(it.raw_kind())
    })?;
    Ok(element.map(|it| it.node_key()))
}

pub fn element_of_class_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    psi_class: &str,
    follow_macro_expansions: bool,
) -> HookResult<Option<NodeKey>> {
    let is_instance = psi_class_matcher(psi_class)?;
    let element = element_at_marker(db, file, offset, follow_macro_expansions, is_instance)?;
    Ok(element.map(|it| it.node_key()))
}

/// `TargetElementUtil.adjustOffset`: the offset of the identifier the caret is at or right
/// after.
pub fn adjust_offset(text: &str, offset: TextSize) -> TextSize {
    let is_identifier_part = |offset: usize| {
        text[offset..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    };
    let offset = usize::from(offset);
    let corrected = if offset >= text.len() || !is_identifier_part(offset) {
        offset.checked_sub(1)
    } else {
        Some(offset)
    };
    let adjusted = corrected
        .filter(|it| text.is_char_boundary(*it) && is_identifier_part(*it))
        .unwrap_or(offset);
    TextSize::new(adjusted as u32)
}

/// `TargetElementUtil.findTargetElement(editor, REFERENCED_ELEMENT | ELEMENT_NAME_ACCEPTED)`:
/// the element the reference at the caret resolves to, or the named element whose name is at
/// the caret.
pub fn find_target_element(db: &RoverDb, editor: &Editor) -> Option<AnyRsElement> {
    let root = db.rust_syntax(editor.file_id())?;
    let offset = adjust_offset(editor.text(), editor.caret_offset());
    let token = find_element_at(&root, offset)?;
    if let Some(capture) = RsFormatCaptureReference::at_offset(db, &token, offset) {
        return capture.resolve(db);
    }
    for node in token.parent_ancestors() {
        let element = PsiNode::new(RsNode::from(node.clone()));
        if !element.is_reference_element() {
            continue;
        }
        let Some(reference) = element.reference(db) else {
            continue;
        };
        let range = reference.range_in_element(db) + node.text_range().start();
        if range.contains_inclusive(offset) {
            if let Some(target) = reference.resolve(db) {
                return Some(target);
            }
            break;
        }
    }
    named_element(db, &token)
}

/// `TargetElementUtil.findReference(editor, offset)`: the element of the reference at the caret,
/// resolved or not.
pub fn reference_element_at_caret(db: &RoverDb, editor: &Editor) -> Option<SyntaxNode> {
    let root = db.rust_syntax(editor.file_id())?;
    let offset = adjust_offset(editor.text(), editor.caret_offset());
    let token = find_element_at(&root, offset)?;
    token.parent_ancestors().find(|node| {
        let element = PsiNode::new(RsNode::from(node.clone()));
        element.is_reference_element()
            && element.reference(db).is_some_and(|reference| {
                (reference.range_in_element(db) + node.text_range().start())
                    .contains_inclusive(offset)
            })
    })
}

/// `myFixture.elementAtCaret`: `TargetElementUtil.findTargetElement(editor,
/// REFERENCED_ELEMENT_ACCEPTED | ELEMENT_NAME_ACCEPTED)` with `RsTargetElementEvaluator`. The
/// target of the reference at the caret, else the named element whose name is at the caret.
pub fn element_at_caret(db: &RoverDb, editor: &Editor) -> Option<AnyRsElement> {
    let root = db.rust_syntax(editor.file_id())?;
    let offset = adjust_offset(editor.text(), editor.caret_offset());
    let token = find_element_at(&root, offset)?;
    if let Some(capture) = RsFormatCaptureReference::at_offset(db, &token, offset) {
        return capture.resolve(db);
    }
    let evaluator = RsTargetElementEvaluator;
    let reference = token.parent_ancestors().find_map(|node| {
        let element = PsiNode::new(RsNode::from(node.clone()));
        if !element.is_reference_element() {
            return None;
        }
        let reference = element.reference(db)?;
        let range = reference.range_in_element(db) + node.text_range().start();
        range.contains_inclusive(offset).then_some(reference)
    });
    if let Some(reference) = reference {
        let target = evaluator
            .get_element_by_reference(
                db,
                reference.as_ref(),
                RsTargetElementEvaluator::ELEMENT_NAME_ACCEPTED,
            )
            .or_else(|| reference.resolve(db));
        if target.is_some() {
            return target;
        }
    }
    named_element(db, &token)
}

/// `defMapService.getOrUpdateIfNeeded(file.crate.id).timestamp`.
pub fn def_map_timestamp(db: &RoverDb, file: FileId) -> HookResult<i64> {
    use rover_core::resolve2::def_map_service::DefMapServiceExt;

    let root = rover_core::psi::rs_file::RsFile::from_file_id(db, file)
        .ok_or_else(|| HookError::Failed(format!("{file:?} is not a Rust file")))?;
    let crate_id = root
        .psi_node()
        .upcast()
        .containing_crate(db)
        .id()
        .ok_or_else(|| HookError::Failed("the file has no crate".to_owned()))?;
    let def_map = db
        .def_map_service()
        .get_or_update_if_needed(db, crate_id)
        .ok_or_else(|| HookError::Failed("the crate has no def map".to_owned()))?;
    Ok(def_map.timestamp)
}

/// The answers of the yes/no dialogs of find usages, `withTestDialog`.
struct TestDialog(Option<bool>);

impl FindUsagesUi for TestDialog {
    fn show_yes_no_dialog(&mut self, _title: &str, message: &str) -> bool {
        self.0
            .unwrap_or_else(|| panic!("a dialog was shown without a test dialog: {message}"))
    }
}

/// `myFixture.findUsages(element)`: the references to the named element whose name is at
/// `offset` and to the secondary elements of its find usages handler.
pub fn find_usages(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    dialog: Option<bool>,
) -> HookResult<Vec<FoundUsage>> {
    if let Some(toml) = db.parse_toml_file(file) {
        return find_cargo_feature_usages(db, toml.syntax(), offset);
    }
    let root = db
        .rust_syntax(file)
        .ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))?;
    let source = find_element_at(&root, offset)
        .and_then(|token| named_element(db, &token))
        .ok_or_else(|| HookError::Failed("Element not found".to_owned()))?;
    let handler = RsFindUsagesHandlerFactory.create_find_usages_handler(
        db,
        &source,
        false,
        &mut TestDialog(dialog),
    );
    Ok(found_usages(db, &handler, false))
}

/// The usages the references found by `handler` are, at the start of the reference element, or
/// at the start of the referenced range with `at_range`.
fn found_usages(db: &RoverDb, handler: &RsFindUsagesHandler, at_range: bool) -> Vec<FoundUsage> {
    let mut usages = Vec::new();
    for reference in handler.find_references(db, None) {
        let usage = reference.element().psi();
        let Some(file) = usage.file_id().and_then(|it| db.file_path(it)) else {
            continue;
        };
        let Some(syntax) = usage.try_syntax(db) else {
            continue;
        };
        let usage_type = RsUsageTypeProvider
            .get_usage_type(db, &SyntaxElement::Node(syntax.clone()))
            .map(|it| it.to_string());
        let mut offset = syntax.text_range().start();
        if at_range {
            offset += reference.range_in_element(db).start();
        }
        usages.push(FoundUsage {
            file,
            offset,
            usage_type,
        });
    }
    usages
}

/// `myFixture.getUsageViewTreeTextRepresentation(findElementInEditor<RsNamedElement>())`: the
/// targets and usages `FindUsagesManager.doFindUsages` shows for the handler of the element.
pub fn usage_view(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    follow_macro_expansions: bool,
    dialog: Option<bool>,
) -> HookResult<UsageViewContent> {
    let source = element_at_marker(db, file, offset, follow_macro_expansions, |it| {
        AnyRsNamedElement::can_cast(it.raw_kind())
    })?
    .and_then(AnyRsElement::from_psi_node)
    .ok_or_else(|| HookError::Failed("No RsNamedElement at the `//^` marker".to_owned()))?;
    let handler = RsFindUsagesHandlerFactory.create_find_usages_handler(
        db,
        &source,
        false,
        &mut TestDialog(dialog),
    );
    let element_type = RsDescriptionProvider
        .get_element_description(db, &source, ElementDescriptionLocation::UsageViewType)
        .unwrap_or_else(|| RsFindUsagesProvider.get_type(&source).to_owned());
    let targets = handler
        .primary_and_secondary_elements()
        .iter()
        .map(|element| {
            get_presentation(db, element)
                .presentable_text
                .or_else(|| {
                    RsDescriptionProvider.get_element_description(
                        db,
                        element,
                        ElementDescriptionLocation::UsageViewNodeText,
                    )
                })
                .unwrap_or_default()
        })
        .collect();
    Ok(UsageViewContent {
        targets_node_text: element_type.capitalized(),
        targets,
        usages: found_usages(db, &handler, true),
    })
}

/// `myFixture.findUsages(element)` for the feature declared by the `Cargo.toml` key segment
/// whose name is at `offset`: `CargoTomlFindUsagesHandlerFactory` creates a plain
/// `FindUsagesHandler`, so the usages are the references to the key segment from the
/// `Cargo.toml` files and the `cfg` attributes of the project.
fn find_cargo_feature_usages(
    db: &RoverDb,
    root: &SyntaxNode,
    offset: TextSize,
) -> HookResult<Vec<FoundUsage>> {
    let source = find_element_at(root, offset)
        .and_then(|token| token.parent())
        .filter(|node| TomlKeySegment::can_cast(node.kind()))
        .map(SyntaxElement::Node)
        .filter(|element| CargoTomlFindUsagesHandlerFactory.can_find_usages(db, element))
        .ok_or_else(|| HookError::Failed("Element not found".to_owned()))?;
    let handler = CargoTomlFindUsagesHandlerFactory.create_find_usages_handler(&source, false);
    let target = handler.psi_element().as_node().map(SyntaxNode::node_key);
    let resolves_to_target = |segments: Vec<TomlKeySegment>| {
        segments
            .iter()
            .any(|it| Some(it.syntax().node_key()) == target)
    };
    let project_dirs: Vec<VfsPath> = db
        .cargo_projects()
        .into_iter()
        .flat_map(|it| it.all_projects())
        .filter_map(|it| it.root_dir())
        .collect();
    let mut usages = Vec::new();
    for file in db.files().file_ids() {
        let Some(data) = db.file_data(file) else {
            continue;
        };
        let path = data.path();
        // `GlobalSearchScope.projectScope`: the content of the project, with the packages
        // inside the project directory that are not workspace members.
        let in_project = GlobalSearchScope::Project.contains(file, data.source_root())
            || (data.source_root() == SourceRootKind::Library
                && project_dirs.iter().any(|dir| path.starts_with(dir)));
        if !in_project {
            continue;
        }
        let hosts: Vec<SyntaxNode> = match data.kind() {
            FileKind::Toml => db.parse_toml_file(file).map_or_else(Vec::new, |toml| {
                toml.syntax()
                    .descendants()
                    .filter(|node| {
                        CargoTomlReferenceContributor::get_references(db, node)
                            .into_iter()
                            .any(|reference| match reference {
                                CargoTomlReference::FeatureDependency(it) => {
                                    resolves_to_target(it.multi_resolve(db))
                                }
                                CargoTomlReference::DependencyFeature(it) => {
                                    resolves_to_target(it.multi_resolve(db))
                                }
                                CargoTomlReference::Workspace(it) => {
                                    resolves_to_target(it.resolve(db).into_iter().collect())
                                }
                                CargoTomlReference::Dependency(_) | CargoTomlReference::File(_) => {
                                    false
                                }
                            })
                    })
                    .collect()
            }),
            FileKind::Rust => db.rust_syntax(file).map_or_else(Vec::new, |root| {
                root.descendants()
                    .filter(|node| {
                        RsCargoTomlIntegrationReferenceContributor::get_references(db, node)
                            .into_iter()
                            .any(|it| resolves_to_target(it.multi_resolve(db)))
                    })
                    .collect()
            }),
            FileKind::Other => Vec::new(),
        };
        usages.extend(hosts.into_iter().map(|host| {
            FoundUsage {
                file: path.to_owned(),
                offset: host.text_range().start(),
                usage_type: CargoTomlUsageTypeProvider
                    .get_usage_type(db, &SyntaxElement::Node(host))
                    .map(|it| it.to_string()),
            }
        }));
    }
    Ok(usages)
}
