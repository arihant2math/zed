//! Presentation: line markers, inlay hints, folding, structure view and documentation, the way
//! the IntelliJ daemon and views collect them from the Rust extensions.

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_core::doc::RsDocPipelineRsDocAndAttributeOwnerExt as _;
use rover_core::doc::psi::RsDocComment;
use rover_core::macros::rs_expanded_element::RsExpandedElementSyntaxTokenExt as _;
use rover_core::presentation::utils::get_presentation;
use rover_core::psi::attr_cache::AttrCache;
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode as _, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsDocAndAttributeOwner, RsAbstractableExt as _, RsAbstractableOwner,
    RsNamedElement as _, RsReferenceElement,
};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_db::RoverDb;
use rover_ide::docs::rs_documentation_provider::RsDocumentationProvider;
use rover_ide::folding::rs_folding_builder::{CodeFoldingSettings, RsFoldingBuilder};
use rover_ide::framework::{
    CommonCodeStyleSettings, Editor, FoldingDescriptor, InlayHint, InlayHintKind,
    InlayHintPresentation, LineMarkerInfo, ParameterInfo, StructureViewElement, find_element_at,
};
use rover_ide::hints::code_vision::{
    RsImplementationsCodeVisionProvider, RsReferenceCodeVisionProvider,
};
use rover_ide::hints::parameter::{
    InlayParameterHintsProvider, RsAsyncParameterInfoHandler, RsGenericParameterInfoHandler,
    RsInlayParameterHintsProvider, RsParameterInfoHandler, RsStructLiteralParameterInfoHandler,
};
use rover_ide::hints::rs_implementation_text_selectioner::{
    ImplementationTextSelectioner, RsImplementationTextSelectioner,
};
use rover_ide::hints::type_::rs_chain_method_type_hints_provider::{
    RsChainMethodTypeHintsProvider, RsChainMethodTypeHintsProviderSettings,
};
use rover_ide::hints::type_::rs_inlay_type_hints_provider::RsInlayTypeHintsProvider;
use rover_ide::hints::value::rs_inlay_value_hints_provider::RsInlayValueHintsProvider;
use rover_ide::line_markers::{
    CargoExecutableRunLineMarkerContributor, CargoTestRunLineMarkerContributor,
    GutterIconNavigationHandler, RsCrateDocLineMarkerProvider, RsImplsLineMarkerProvider,
    RsMethodLineSeparatorProvider, RsRecursiveCallLineMarkerProvider,
    RsTraitItemImplLineMarkerProvider,
};
use rover_ide::structure::rs_structure_view_model::RsStructureViewModel;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_test_harness::hooks::{
    CodeVisionLens, DocLinkContext, HookError, HookResult, ParameterInfoHandlerKind,
};
use rover_test_harness::markers::HintMarker;
use rover_toml::toml::{
    CargoCrateDocLineMarkerProvider, CargoFeatureLineMarkerProvider, CargoFeatureNavigationHandler,
    ToggleFeatureAction,
};

use super::resolve::{
    adjust_offset, element_at_caret, element_at_marker, find_target_element,
    reference_element_at_caret,
};

fn rs_file(db: &RoverDb, file: FileId) -> HookResult<RsFile> {
    RsFile::from_file_id(db, file).ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))
}

fn root(db: &RoverDb, file: FileId) -> HookResult<SyntaxNode> {
    db.rust_syntax(file)
        .ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))
}

/// `DaemonCodeAnalyzerImpl.getLineMarkers` after highlighting: the markers of all line marker
/// providers and run line marker contributors.
pub fn line_markers(db: &RoverDb, file: FileId) -> HookResult<Vec<LineMarkerInfo>> {
    Ok(line_markers_with_handlers(db, file)?
        .into_iter()
        .map(|(marker, _)| marker)
        .collect())
}

/// The anchors of the separators `RsMethodLineSeparatorProvider` draws in `file`.
pub fn method_line_separators(
    db: &RoverDb,
    file: FileId,
    show_method_separators: bool,
) -> HookResult<Vec<TextRange>> {
    let provider = RsMethodLineSeparatorProvider {
        show_method_separators,
    };
    Ok(root(db, file)?
        .descendants_with_tokens()
        .filter_map(|element| provider.get_line_marker_info(db, &element))
        .map(|it| it.range)
        .collect())
}

/// The URLs the navigation handlers of [`line_markers`] open in the browser.
pub fn line_marker_browser_urls(db: &RoverDb, file: FileId) -> HookResult<Vec<Option<String>>> {
    Ok(line_markers_with_handlers(db, file)?
        .into_iter()
        .map(|(_, handler)| match handler {
            Some(NavigationHandler::Gutter(GutterIconNavigationHandler::OpenUrl(url))) => Some(url),
            _ => None,
        })
        .collect())
}

/// Invokes the navigation handler of the marker at `index` of [`line_markers`] on its anchor.
pub fn invoke_line_marker_navigation_handler(
    db: &RoverDb,
    file: FileId,
    index: usize,
) -> HookResult<()> {
    let markers = line_markers_with_handlers(db, file)?;
    let Some((marker, handler)) = markers.into_iter().nth(index) else {
        return Err(HookError::Failed(format!("no line marker #{index}")));
    };
    let handler = handler
        .ok_or_else(|| HookError::Failed("the line marker has no navigation handler".to_owned()))?;
    let root = match db.parse_toml_file(file) {
        Some(toml) => toml.syntax().clone(),
        None => root(db, file)?,
    };
    let element = root.covering_element(marker.range);
    match handler {
        NavigationHandler::Gutter(GutterIconNavigationHandler::OpenUrl(_))
        | NavigationHandler::CargoFeature(CargoFeatureNavigationHandler::OpenSettings) => {}
        NavigationHandler::CargoFeature(CargoFeatureNavigationHandler::ToggleFeature) => {
            ToggleFeatureAction.navigate(db, &element);
        }
    }
    Ok(())
}

/// The implementations the navigation handler of the marker at `index` of [`line_markers`] lists
/// in its popup: `ImplsNavigationGutterIconRenderer.navigateToItems` in unit test mode, rendered
/// by `RsGoToImplRenderer` and sorted by `PsiElementListCellRenderer.getComparingObject`.
pub fn line_marker_rendered_impls(
    db: &RoverDb,
    file: FileId,
    index: usize,
) -> HookResult<Vec<String>> {
    let markers = line_markers_with_handlers(db, file)?;
    let Some((marker, _)) = markers.into_iter().nth(index) else {
        return Err(HookError::Failed(format!("no line marker #{index}")));
    };
    let element = root(db, file)?.covering_element(marker.range);
    let impls = RsImplsLineMarkerProvider::impls_query(db, &element).ok_or_else(|| {
        HookError::Failed("the line marker does not list implementations".to_owned())
    })?;
    let mut items: Vec<(String, String)> = impls
        .iter()
        .map(|it| {
            let target = impl_renderer_target(db, it);
            let presentation = get_presentation(db, &target);
            let text = presentation.presentable_text.unwrap_or_else(|| {
                AnyRsNamedElement::from_psi_node(target.psi())
                    .and_then(|named| named.name(db))
                    .map_or_else(
                        || target.psi().text(db).to_string(),
                        |name| name.to_string(),
                    )
            });
            let comparing = match presentation.location_string {
                Some(container) => format!("{text} {container}"),
                None => text.clone(),
            };
            (comparing, text)
        })
        .collect();
    items.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(items.into_iter().map(|(_, text)| text).collect())
}

/// `RsGoToImplRenderer.getTarget`: members of impls and traits are shown as their owner.
fn impl_renderer_target(db: &RoverDb, element: &AnyRsElement) -> AnyRsElement {
    let Some(abstractable) = AnyRsAbstractable::from_psi_node(element.psi()) else {
        return element.clone();
    };
    let owner = match abstractable.owner(db) {
        RsAbstractableOwner::Impl { impl_, .. } => AnyRsElement::from_psi_node(impl_.psi()),
        RsAbstractableOwner::Trait(trait_) => AnyRsElement::from_psi_node(trait_.psi()),
        RsAbstractableOwner::Free | RsAbstractableOwner::Foreign => None,
    };
    owner.unwrap_or_else(|| element.clone())
}

/// The click handler of a line marker.
enum NavigationHandler {
    Gutter(GutterIconNavigationHandler),
    CargoFeature(CargoFeatureNavigationHandler),
}

/// The line markers of `file` in document order, with the browser navigation handlers of
/// those that have one.
fn line_markers_with_handlers(
    db: &RoverDb,
    file: FileId,
) -> HookResult<Vec<(LineMarkerInfo, Option<NavigationHandler>)>> {
    let mut markers = match db.parse_toml_file(file) {
        Some(toml) => toml_line_markers(db, toml.syntax()),
        None => rust_line_markers(db, &root(db, file)?),
    };
    markers.sort_by_key(|(marker, _)| marker.range.start());
    Ok(markers)
}

fn toml_line_markers(
    db: &RoverDb,
    root: &SyntaxNode,
) -> Vec<(LineMarkerInfo, Option<NavigationHandler>)> {
    let elements: Vec<SyntaxElement> = root.descendants_with_tokens().collect();
    let mut markers: Vec<_> = CargoCrateDocLineMarkerProvider
        .collect_slow_line_markers(db, &elements)
        .into_iter()
        .map(|it| (it.info, it.nav_handler.map(NavigationHandler::Gutter)))
        .collect();
    markers.extend(
        CargoFeatureLineMarkerProvider
            .collect_slow_line_markers(db, &elements)
            .into_iter()
            .map(|it| (it.info, it.nav_handler.map(NavigationHandler::CargoFeature))),
    );
    markers
}

fn rust_line_markers(
    db: &RoverDb,
    root: &SyntaxNode,
) -> Vec<(LineMarkerInfo, Option<NavigationHandler>)> {
    let elements: Vec<SyntaxElement> = root.descendants_with_tokens().collect();
    let trait_items = RsTraitItemImplLineMarkerProvider::default();
    let mut markers = Vec::new();
    for element in &elements {
        if let Some(marker) = RsCrateDocLineMarkerProvider.get_line_marker_info(db, element) {
            markers.push((
                marker.info,
                marker.nav_handler.map(NavigationHandler::Gutter),
            ));
        }
        if let Some(marker) = trait_items.collect_navigation_markers(db, element) {
            markers.push((marker, None));
        }
        for info in [
            CargoExecutableRunLineMarkerContributor.get_info(db, element),
            CargoTestRunLineMarkerContributor.get_info(db, element),
        ]
        .into_iter()
        .flatten()
        {
            markers.push((
                LineMarkerInfo {
                    range: element.text_range(),
                    icon: rover_base::icons::RsIcons::TEST_MARK,
                    tooltip: Some(info.tooltip),
                    alignment: rover_ide::framework::GutterIconAlignment::Center,
                    targets: Vec::new(),
                },
                None,
            ));
        }
    }
    for marker in RsImplsLineMarkerProvider
        .collect_slow_line_markers(db, &elements)
        .into_iter()
        .chain(RsRecursiveCallLineMarkerProvider.collect_slow_line_markers(db, &elements))
    {
        markers.push((
            marker.info,
            marker.nav_handler.map(NavigationHandler::Gutter),
        ));
    }
    markers
}

/// `InlayPresentation.toString()`: sequences in brackets, separated by spaces.
fn presentation_to_string(presentation: &InlayHintPresentation) -> String {
    match presentation {
        InlayHintPresentation::Text(text) => text.clone(),
        InlayHintPresentation::Sequence(parts) => format!(
            "[{}]",
            parts
                .iter()
                .map(presentation_to_string)
                .collect::<Vec<_>>()
                .join(" ")
        ),
        InlayHintPresentation::Collapsible {
            collapsed,
            expanded,
            starts_collapsed,
        } => presentation_to_string(if *starts_collapsed {
            collapsed
        } else {
            expanded
        }),
        InlayHintPresentation::Navigable { inner, .. }
        | InlayHintPresentation::WithTooltip { inner, .. } => presentation_to_string(inner),
    }
}

/// The hints of the provider of `kind`, rendered like `LinearOrderInlayRenderer.toString()`.
pub fn inlay_hints(db: &RoverDb, file: FileId, kind: InlayHintKind) -> HookResult<Vec<HintMarker>> {
    let file = rs_file(db, file)?;
    let hints = match kind {
        InlayHintKind::Type => RsInlayTypeHintsProvider.collect_hints(
            db,
            &file,
            RsInlayTypeHintsProvider.create_settings(),
            None,
        ),
        InlayHintKind::Chaining => RsChainMethodTypeHintsProvider.collect_hints(
            db,
            &file,
            RsChainMethodTypeHintsProvider.create_settings(),
            None,
        ),
        InlayHintKind::Other => {
            let provider = RsInlayValueHintsProvider;
            provider.collect(db, &file, &provider.create_settings())
        }
        InlayHintKind::Parameter => {
            return Err(HookError::Unsupported(format!(
                "inlay hints of kind {kind:?} are not wired"
            )));
        }
    };
    Ok(hint_markers(&hints))
}

/// The hints of `RsChainMethodTypeHintsProvider` with its `showSameConsecutiveTypes` setting.
pub fn chain_method_hints(
    db: &RoverDb,
    file: FileId,
    show_same_consecutive_types: bool,
) -> HookResult<Vec<HintMarker>> {
    let file = rs_file(db, file)?;
    let settings = RsChainMethodTypeHintsProviderSettings {
        show_same_consecutive_types,
        ..RsChainMethodTypeHintsProvider.create_settings()
    };
    let hints = RsChainMethodTypeHintsProvider.collect_hints(db, &file, settings, None);
    Ok(hint_markers(&hints))
}

fn hint_markers(hints: &[InlayHint]) -> Vec<HintMarker> {
    hints
        .iter()
        .map(|hint| HintMarker {
            offset: hint.offset,
            text: presentation_to_string(&hint.presentation),
        })
        .collect()
}

/// `ParameterHintsPass.doCollectInformation` over the whole file. The provider has an empty
/// default exclude list, so every hint of a call is shown.
pub fn parameter_hints(db: &RoverDb, file: FileId, smart: bool) -> HookResult<Vec<HintMarker>> {
    let root = root(db, file)?;
    let range = root.text_range();
    let provider = RsInlayParameterHintsProvider;
    let mut hints = Vec::new();
    for node in root.descendants() {
        let element = PsiNode::new(RsNode::from(node));
        for hint in provider.parameter_hints(db, &element, smart) {
            if !(range.start() <= hint.offset && hint.offset <= range.end()) {
                continue;
            }
            hints.push(HintMarker {
                offset: hint.offset,
                text: provider.inlay_presentation(&hint.text),
            });
        }
    }
    Ok(hints)
}

/// `InlayHintsUtils.getTextRangeWithoutLeadingCommentsAndWhitespaces`.
fn range_without_leading_comments(node: &SyntaxNode) -> TextRange {
    let start = node
        .children_with_tokens()
        .find(|child| !SyntaxKind::from_raw(child.kind()).is_some_and(SyntaxKind::is_trivia))
        .map_or(node.text_range().start(), |child| {
            child.text_range().start()
        });
    TextRange::new(start, node.text_range().end())
}

/// The entries of `RsReferenceCodeVisionProvider` and then of
/// `RsImplementationsCodeVisionProvider`, which is ordered after it, each computed by
/// `CodeVisionProviderBase.computeForEditor` over the elements of the file.
pub fn code_vision(
    db: &RoverDb,
    file: FileId,
    slow_usages: bool,
) -> HookResult<Vec<CodeVisionLens>> {
    let rs_file = rs_file(db, file)?;
    let root = root(db, file)?;
    let elements: Vec<(AnyRsElement, TextRange)> = root
        .descendants()
        .filter_map(|node| {
            let element = AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(node.clone())))?;
            Some((element, range_without_leading_comments(&node)))
        })
        .collect();
    let file_element = AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(root.clone())))
        .ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))?;
    let references = RsReferenceCodeVisionProvider {
        usage_enabled: true,
        usage_slow_enabled: slow_usages,
    };
    let implementations = RsImplementationsCodeVisionProvider::default();
    let mut lenses = Vec::new();
    if references.accepts_file(&file_element) {
        for (element, range) in &elements {
            if !references.accepts_element(db, element) {
                continue;
            }
            if let Some(text) = references.get_hint(db, element, rs_file.psi_node()) {
                lenses.push(CodeVisionLens {
                    provider_id: references.id().into(),
                    range: *range,
                    text,
                });
            }
        }
    }
    if implementations.accepts_file(&file_element) {
        for (element, range) in &elements {
            if !implementations.accepts_element(db, element) {
                continue;
            }
            if let Some(text) = implementations.get_hint(db, element) {
                lenses.push(CodeVisionLens {
                    provider_id: implementations.id().into(),
                    range: *range,
                    text,
                });
            }
        }
    }
    Ok(lenses)
}

/// `RsVcsCodeVisionContext.isAccepted` in unit test mode, where the
/// `org.rust.code.vision.author` registry key is not consulted.
fn is_vcs_code_vision_accepted(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::FUNCTION
            | SyntaxKind::STRUCT_ITEM
            | SyntaxKind::ENUM_ITEM
            | SyntaxKind::TRAIT_ITEM
            | SyntaxKind::IMPL_ITEM
            | SyntaxKind::TYPE_ALIAS
            | SyntaxKind::CONSTANT
            | SyntaxKind::MACRO
            | SyntaxKind::MACRO_2
            | SyntaxKind::MOD_ITEM
            | SyntaxKind::MOD_DECL_ITEM
            | SyntaxKind::TRAIT_ALIAS
    )
}

/// `VcsCodeVisionProvider.computeCodeVision` after `preparePreview`: every element accepted by
/// `RsVcsCodeVisionContext`, in pre-order, gets the text of the preview author info
/// `VcsCodeAuthorInfo("John Smith", 2, false)`, a main author with other unmodified authors.
pub fn vcs_code_vision(db: &RoverDb, file: FileId) -> HookResult<Vec<CodeVisionLens>> {
    const PROVIDER_ID: &str = "vcs.code.vision";
    let (main_author, other_authors_count) = ("John Smith", 2);
    let text = format!("{main_author} +{other_authors_count}");
    let root = root(db, file)?;
    Ok(root
        .descendants()
        .filter(|node| SyntaxKind::from_raw(node.kind()).is_some_and(is_vcs_code_vision_accepted))
        .map(|node| CodeVisionLens {
            provider_id: PROVIDER_ID.into(),
            range: range_without_leading_comments(&node),
            text: text.clone(),
        })
        .collect())
}

pub fn folding_regions(db: &RoverDb, file: FileId) -> HookResult<Vec<FoldingDescriptor>> {
    let rs_file = rs_file(db, file)?;
    let mut document =
        rover_db::edit::Document::new(file, db.file_text(file).unwrap_or_default().to_string());
    let regions = RsFoldingBuilder::build_fold_regions(
        db,
        &rs_file.syntax_node(db),
        &mut document,
        false,
        &CommonCodeStyleSettings::default(),
        &CodeFoldingSettings::default(),
    );
    // The folding model rejects a region with the range of an existing one.
    let mut ranges = rustc_hash::FxHashSet::default();
    Ok(regions
        .into_iter()
        .filter(|it| ranges.insert(it.range))
        .collect())
}

/// The children of the root of the structure view of a file.
pub fn structure_view(db: &RoverDb, file: FileId) -> HookResult<Vec<StructureViewElement>> {
    let file = RsFileBase::from_file_id(db, file)
        .ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))?;
    let model = RsStructureViewModel::new(None, file, false);
    Ok(model.root().to_structure_view_element(db).children)
}

/// `DocumentationManager.findTargetElement`: the custom documentation element of the provider,
/// the target of the reference or the declaration at the caret, or the element of an unresolved
/// reference at the caret; with the leaf at the caret.
fn documentation_target(
    db: &RoverDb,
    editor: &Editor,
) -> HookResult<Option<(SyntaxElement, SyntaxElement)>> {
    let root = root(db, editor.file_id())?;
    let offset = adjust_offset(editor.text(), editor.caret_offset());
    let Some(original) = find_element_at(&root, offset) else {
        return Ok(None);
    };
    if let Some(custom) = RsDocumentationProvider.get_custom_documentation_element(db, &original) {
        return Ok(Some((custom, original.into())));
    }
    let target = find_target_element(db, editor)
        .map(|target| target.syntax(db))
        .or_else(|| reference_element_at_caret(db, editor));
    Ok(target.map(|target| (target.into(), original.into())))
}

pub fn documentation(db: &RoverDb, editor: &Editor) -> HookResult<Option<String>> {
    Ok(
        documentation_target(db, editor)?.and_then(|(element, original)| {
            RsDocumentationProvider.generate_doc(db, &element, Some(&original))
        }),
    )
}

pub fn rendered_documentation(db: &RoverDb, editor: &Editor) -> HookResult<Option<String>> {
    let (element, _) = documentation_target(db, editor)?
        .ok_or_else(|| HookError::Failed("no documentation target at the caret".to_owned()))?;
    let SyntaxElement::Node(element) = element else {
        return Ok(None);
    };
    let Some(owner) = AnyRsDocAndAttributeOwner::from_psi_node(PsiNode::new(RsNode::from(element)))
    else {
        return Ok(None);
    };
    let rendered: Vec<String> = owner
        .doc_elements(db, true)
        .filter_map(|it| it.cast::<RsDocComment>())
        .filter_map(|comment| RsDocumentationProvider.generate_rendered_doc(db, &comment))
        .collect();
    Ok(Some(rendered.join("\n")))
}

pub fn documentation_element_for_link(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    link: &str,
    follow_macro_expansions: bool,
) -> HookResult<Option<NodeKey>> {
    let context = element_at_marker(db, file, offset, follow_macro_expansions, |it| {
        AnyRsNamedElement::can_cast(it.raw_kind())
    })?
    .ok_or_else(|| HookError::Failed("no named element at the context offset".to_owned()))?;
    let context = SyntaxElement::Node(context.syntax(db));
    Ok(RsDocumentationProvider
        .get_documentation_element_for_link(db, link, &context)
        .and_then(SyntaxElement::into_node)
        .map(|it| it.node_key()))
}

pub fn documentation_link_target_file(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    context: DocLinkContext,
    link: &str,
    follow_macro_expansions: bool,
) -> HookResult<Option<VfsPath>> {
    let context = match context {
        DocLinkContext::NamedElement => {
            let element = element_at_marker(db, file, offset, follow_macro_expansions, |it| {
                AnyRsNamedElement::can_cast(it.raw_kind())
            })?
            .ok_or_else(|| {
                HookError::Failed("no named element at the context offset".to_owned())
            })?;
            SyntaxElement::Node(element.syntax(db))
        }
        DocLinkContext::Leaf => {
            let token = find_element_at(&root(db, file)?, offset)
                .ok_or_else(|| HookError::Failed("no element at the context offset".to_owned()))?;
            let expanded = follow_macro_expansions
                .then(|| token.find_expansion_elements(db, &AttrCache::NoCache))
                .flatten()
                .and_then(|it| <[SyntaxToken; 1]>::try_from(it).ok());
            match expanded {
                Some([expanded]) => SyntaxElement::Token(expanded),
                None => SyntaxElement::Token(token),
            }
        }
    };
    let Some(target) = RsDocumentationProvider
        .get_documentation_element_for_link(db, link, &context)
        .and_then(SyntaxElement::into_node)
    else {
        return Ok(None);
    };
    let path = PsiNode::new(RsNode::from(target))
        .containing_file(db)
        .and_then(|it| it.rs_file_skipping_code_fragments(db))
        .and_then(|it| it.path(db))
        .ok_or_else(|| HookError::Failed("the link target is not in a file".to_owned()))?;
    Ok(Some(path))
}

pub fn quick_navigation_info(db: &RoverDb, editor: &Editor) -> HookResult<Option<String>> {
    Ok(
        documentation_target(db, editor)?.and_then(|(element, original)| {
            RsDocumentationProvider.get_quick_navigate_info(db, &element, Some(&original))
        }),
    )
}

/// `ShowImplementationsAction` at the caret, the way `PsiImplementationViewSession` collects the
/// target element, or else the first variant of the reference at the caret, and
/// `ImplementationViewComponent.getNewText` renders it.
pub fn implementation_view_text(db: &RoverDb, editor: &Editor) -> HookResult<Option<String>> {
    let element = element_at_caret(db, editor)
        .or_else(|| {
            let element = PsiNode::new(RsNode::from(reference_element_at_caret(db, editor)?));
            element.reference(db)?.multi_resolve(db).into_iter().next()
        })
        .map(|it| it.psi());
    Ok(element.map(|element| implementation_text(db, &element)))
}

/// The whole lines spanned by the text `RsImplementationTextSelectioner` selects for `element`,
/// without trailing line breaks of the selection.
fn implementation_text(db: &RoverDb, element: &PsiNode<RsNode>) -> String {
    let text = element.syntax(db).root().text();
    let start = usize::from(RsImplementationTextSelectioner.text_start_offset(db, element));
    let mut end = usize::from(RsImplementationTextSelectioner.text_end_offset(db, element));
    while end > start && matches!(text.as_bytes()[end - 1], b'\n' | b'\r') {
        end -= 1;
    }
    let line_start = text[..start].rfind('\n').map_or(0, |it| it + 1);
    let line_end = text[end..].find('\n').map_or(text.len(), |it| end + it);
    text[line_start..line_end].to_owned()
}

pub fn documentation_urls(db: &RoverDb, editor: &Editor) -> HookResult<Vec<String>> {
    let (element, original) = documentation_target(db, editor)?
        .ok_or_else(|| HookError::Failed("no documentation target at the caret".to_owned()))?;
    Ok(RsDocumentationProvider.get_url_for(db, &element, Some(&original)))
}

/// The parameter info of `handler` at the caret, the way `ShowParameterInfoHandler` drives it.
pub fn parameter_info(
    db: &RoverDb,
    editor: &Editor,
    handler: ParameterInfoHandlerKind,
) -> HookResult<Option<ParameterInfo>> {
    let file = rs_file(db, editor.file_id())?;
    let offset = editor.caret_offset();
    Ok(match handler {
        ParameterInfoHandlerKind::Call => RsParameterInfoHandler.parameter_info(db, &file, offset),
        ParameterInfoHandlerKind::Generic => {
            RsGenericParameterInfoHandler.parameter_info(db, &file, offset)
        }
        ParameterInfoHandlerKind::StructLiteral => {
            RsStructLiteralParameterInfoHandler.parameter_info(db, &file, offset)
        }
    })
}

pub fn run_configurations(_db: &RoverDb, _editor: &Editor) -> HookResult<String> {
    Err(HookError::Unwired("run_configurations"))
}
