//! What the editor shows around the code: document structure, folding, selection ranges,
//! semantic highlighting, inlay hints, parameter info, code lenses and runnables.

use camino::Utf8PathBuf;
use rover_base::colors::RsColor;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::macros::name_identifier;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_db::RoverDb;
use rover_db::edit::Document;
use rover_ide::folding::{CodeFoldingSettings, RsFoldingBuilder};
use rover_ide::framework::{
    CodeVisionEntry, CommonCodeStyleSettings, FileRange, FoldingDescriptor, HighlightRange,
    InlayHint, InlayHintKind, InlayHintPresentation, ParameterInfo, StructureViewElement,
};
use rover_ide::highlight::RsHighlighter;
use rover_ide::hints::code_vision::{
    RsImplementationsCodeVisionProvider, RsReferenceCodeVisionProvider,
};
use rover_ide::hints::parameter::{
    InlayParameterHintsProvider, RsAsyncParameterInfoHandler, RsGenericParameterInfoHandler,
    RsInlayParameterHints, RsInlayParameterHintsProvider, RsParameterInfoHandler,
    RsStructLiteralParameterInfoHandler,
};
use rover_ide::hints::type_::{
    RsChainMethodTypeHintsProvider, RsInlayTypeHintsProvider, descendants_intersecting,
};
use rover_ide::hints::value::RsInlayValueHintsProvider;
use rover_ide::line_markers::{
    CargoExecutableRunLineMarkerContributor, CargoTestRunLineMarkerContributor,
};
use rover_ide::runconfig::command::{
    CargoRunConfigurationProducer, CompositeCargoRunConfigurationProducer, ConfigurationContext,
    ContextElement, Location,
};
use rover_ide::structure::RsPsiStructureViewFactory;
use rover_ide::word_selection::ALL_WORD_SELECTION_HANDLERS;
use rover_syntax::lexer::Lexer;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_toml::toml::{CargoTomlWorkspaceInlayHintsProvider, UtilFileIdExt};

use crate::engine::analysis::{navigation_target, rust_root, token_at};
use crate::engine::diagnostics;
use crate::engine::{CodeVisionOptions, InlayHintsOptions, guarded};
use crate::protocol::{CargoRunnableArgs, Runnable, RunnableArgs};

pub fn structure(db: &RoverDb, file_id: FileId) -> Vec<StructureViewElement> {
    let Some(file) = RsFileBase::from_file_id(db, file_id) else {
        return Vec::new();
    };
    let model = RsPsiStructureViewFactory
        .get_structure_view_builder(file)
        .create_structure_view_model(None);
    let file_range = rust_root(db, file_id).map(|root| root.text_range());
    model
        .root()
        .children(db)
        .iter()
        .map(|child| child.to_structure_view_element(db))
        .filter_map(|element| keep_in_file(element, file_range?))
        .collect()
}

/// Drops the elements of macro expansions, whose ranges are not in the file.
fn keep_in_file(
    mut element: StructureViewElement,
    file_range: TextRange,
) -> Option<StructureViewElement> {
    if !file_range.contains_range(element.range)
        || !element.range.contains_inclusive(element.navigation_offset)
    {
        return None;
    }
    element.children = std::mem::take(&mut element.children)
        .into_iter()
        .filter_map(|child| keep_in_file(child, element.range))
        .collect();
    Some(element)
}

pub fn folding(db: &RoverDb, file_id: FileId) -> Vec<FoldingDescriptor> {
    let (Some(parse), Some(text)) = (db.parse_rust_file(file_id), db.file_text(file_id)) else {
        return Vec::new();
    };
    let mut document = Document::new(file_id, text.to_string());
    RsFoldingBuilder::build_fold_regions(
        db,
        &parse.tree(),
        &mut document,
        false,
        &CommonCodeStyleSettings::default(),
        &CodeFoldingSettings::default(),
    )
    .into_iter()
    .filter(|descriptor| !descriptor.range.is_empty())
    .collect()
}

/// The ranges "extend selection" goes through from `offset`, the smallest first.
pub fn selection_ranges(db: &RoverDb, file_id: FileId, offset: TextSize) -> Vec<TextRange> {
    let (Some(root), Some(text)) = (rust_root(db, file_id), db.file_text(file_id)) else {
        return Vec::new();
    };
    let Some(token) = token_at(&root, offset) else {
        return Vec::new();
    };
    let mut ranges = Vec::new();
    let mut elements: Vec<SyntaxElement> = vec![token.clone().into()];
    elements.extend(token.parent_ancestors().map(SyntaxElement::Node));
    for element in &elements {
        ranges.push(element.text_range());
        for handler in ALL_WORD_SELECTION_HANDLERS {
            if !handler.can_select(element) {
                continue;
            }
            let selected = guarded("word selection", || {
                handler.select(db, element, &text, offset)
            });
            ranges.extend(selected.flatten().into_iter().flatten());
        }
    }
    ranges.retain(|range| range.contains_inclusive(offset) && !range.is_empty());
    ranges.sort_by_key(|range| (range.len(), range.start()));
    ranges.dedup();
    let mut nested: Vec<TextRange> = Vec::new();
    for range in ranges {
        if nested.last().is_none_or(|last| range.contains_range(*last)) {
            nested.push(range);
        }
    }
    nested
}

/// The colors of a file: the lexer colors overlaid with the colors of the annotators.
pub fn highlighting(
    db: &RoverDb,
    file_id: FileId,
    range: Option<TextRange>,
) -> Vec<HighlightRange> {
    let Some(text) = db.file_text(file_id) else {
        return Vec::new();
    };
    let Some(root) = rust_root(db, file_id) else {
        return Vec::new();
    };
    let mut highlights = Vec::new();
    let mut lexer = RsHighlighter.get_highlighting_lexer(&text);
    while let Some(token_type) = lexer.token_type() {
        let token_range = TextRange::new(
            TextSize::new(lexer.token_start() as u32),
            TextSize::new(lexer.token_end() as u32),
        );
        if let Some(color) = RsHighlighter::map(token_type)
            && range.is_none_or(|range| range.intersect(token_range).is_some())
        {
            highlights.push(HighlightRange {
                range: token_range,
                color,
            });
        }
        lexer.advance();
    }
    for (color_range, color) in diagnostics::highlighting_colors(db, file_id, &root) {
        if color != RsColor::CfgDisabledCode
            && !color_range.is_empty()
            && range.is_none_or(|range| range.intersect(color_range).is_some())
        {
            highlights.push(HighlightRange {
                range: color_range,
                color,
            });
        }
    }
    highlights
}

pub fn inlay_hints(db: &RoverDb, range: FileRange, options: InlayHintsOptions) -> Vec<InlayHint> {
    if range.file_id.is_cargo_toml(db) {
        return cargo_toml_inlay_hints(db, range, options);
    }
    let Some(file) = RsFile::from_file_id(db, range.file_id) else {
        return Vec::new();
    };
    let mut hints = Vec::new();
    if options.type_hints {
        let types = guarded("RsInlayTypeHintsProvider", || {
            let provider = RsInlayTypeHintsProvider;
            provider.collect_hints(db, &file, provider.create_settings(), Some(range.range))
        });
        hints.extend(types.into_iter().flatten());
    }
    if options.chaining_hints {
        let chains = guarded("RsChainMethodTypeHintsProvider", || {
            let provider = RsChainMethodTypeHintsProvider;
            provider.collect_hints(db, &file, provider.create_settings(), Some(range.range))
        });
        hints.extend(chains.into_iter().flatten());
    }
    if options.parameter_hints {
        let parameters = guarded("RsInlayParameterHintsProvider", || {
            parameter_hints(db, &file, range.range)
        });
        hints.extend(parameters.into_iter().flatten());
    }
    if options.range_exclusive_hints {
        let values = guarded("RsInlayValueHintsProvider", || {
            let provider = RsInlayValueHintsProvider;
            provider.collect_in_range(db, &file, &provider.create_settings(), Some(range.range))
        });
        hints.extend(values.into_iter().flatten());
    }
    hints.retain(|hint| range.range.contains_inclusive(hint.offset));
    hints.sort_by_key(|hint| hint.offset);
    hints
}

/// The values `Cargo.toml` inherits from the workspace, shown with the type hints.
fn cargo_toml_inlay_hints(
    db: &RoverDb,
    range: FileRange,
    options: InlayHintsOptions,
) -> Vec<InlayHint> {
    if !options.type_hints {
        return Vec::new();
    }
    let Some(file) = db.parse_toml_file(range.file_id) else {
        return Vec::new();
    };
    let mut hints = guarded("CargoTomlWorkspaceInlayHintsProvider", || {
        CargoTomlWorkspaceInlayHintsProvider.collect_hints(db, &file, Some(range.range))
    })
    .unwrap_or_default();
    hints.sort_by_key(|hint| hint.offset);
    hints
}

fn parameter_hints(db: &RoverDb, file: &RsFile, range: TextRange) -> Vec<InlayHint> {
    let smart = RsInlayParameterHints::SMART_OPTION.default_value;
    let root = file.psi_node().syntax(db);
    let mut hints = Vec::new();
    for node in descendants_intersecting(&root, Some(range)) {
        let element = PsiNode::new(RsNode::from(node));
        for info in RsInlayParameterHintsProvider.parameter_hints(db, &element, smart) {
            hints.push(InlayHint {
                offset: info.offset,
                kind: InlayHintKind::Parameter,
                presentation: InlayHintPresentation::text(
                    RsInlayParameterHintsProvider.inlay_presentation(&info.text),
                ),
                padding_left: false,
                padding_right: true,
                relates_to_preceding_text: false,
            });
        }
    }
    hints
}

pub fn signature_help(db: &RoverDb, file_id: FileId, offset: TextSize) -> Option<ParameterInfo> {
    let file = RsFile::from_file_id(db, file_id)?;
    guarded("RsParameterInfoHandler", || {
        RsParameterInfoHandler.parameter_info(db, &file, offset)
    })
    .flatten()
    .or_else(|| {
        guarded("RsStructLiteralParameterInfoHandler", || {
            RsStructLiteralParameterInfoHandler.parameter_info(db, &file, offset)
        })
        .flatten()
    })
    .or_else(|| {
        guarded("RsGenericParameterInfoHandler", || {
            RsGenericParameterInfoHandler.parameter_info(db, &file, offset)
        })
        .flatten()
    })
}

/// The usages and implementations counts shown above declarations.
pub fn code_vision(
    db: &RoverDb,
    file_id: FileId,
    options: CodeVisionOptions,
) -> Vec<CodeVisionEntry> {
    let (Some(root), Some(file)) = (rust_root(db, file_id), RsFile::from_file_id(db, file_id))
    else {
        return Vec::new();
    };
    let references = RsReferenceCodeVisionProvider {
        usage_enabled: options.references,
        usage_slow_enabled: options.references_slow,
    };
    let implementations = RsImplementationsCodeVisionProvider {
        implementation_enabled: options.implementations,
    };
    let mut entries = Vec::new();
    for node in root.descendants() {
        let Some(element) = AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(node.clone())))
        else {
            continue;
        };
        let range = name_identifier(db, &element.psi())
            .map_or_else(|| node.text_range(), |identifier| identifier.text_range());
        if references.accepts_element(db, &element)
            && let Some(text) = guarded("RsReferenceCodeVisionProvider", || {
                references.get_hint(db, &element, file.psi_node())
            })
            .flatten()
        {
            entries.push(CodeVisionEntry {
                range,
                text,
                tooltip: None,
                icon: None,
                targets: Vec::new(),
            });
        }
        if implementations.accepts_element(db, &element)
            && let Some(text) = guarded("RsImplementationsCodeVisionProvider", || {
                implementations.get_hint(db, &element)
            })
            .flatten()
        {
            entries.push(CodeVisionEntry {
                range,
                text,
                tooltip: None,
                icon: None,
                targets: implementations.handle_click(db, &element),
            });
        }
    }
    entries
}

/// The run configurations of the `main` functions, tests, benchmarks and test modules of a
/// file, or only of the one at `offset`, building with the Cargo `profile`.
pub fn runnables(
    db: &RoverDb,
    file_id: FileId,
    offset: Option<TextSize>,
    profile: Option<&str>,
) -> Vec<Runnable> {
    let Some(root) = rust_root(db, file_id) else {
        return Vec::new();
    };
    let mut runnables = Vec::new();
    for token in root
        .descendants_with_tokens()
        .filter_map(SyntaxElement::into_token)
    {
        let element = SyntaxElement::Token(token.clone());
        let has_marker = CargoExecutableRunLineMarkerContributor
            .get_info(db, &element)
            .is_some()
            || CargoTestRunLineMarkerContributor
                .get_info(db, &element)
                .is_some();
        if !has_marker {
            continue;
        }
        let Some(node) = token.parent() else {
            continue;
        };
        if offset.is_some_and(|offset| !node.text_range().contains_inclusive(offset)) {
            continue;
        }
        if let Some(runnable) = guarded("CompositeCargoRunConfigurationProducer", || {
            runnable(db, &node, profile)
        })
        .flatten()
        {
            runnables.push(runnable);
        }
    }
    runnables
}

fn runnable(db: &RoverDb, node: &SyntaxNode, profile: Option<&str>) -> Option<Runnable> {
    let element = PsiNode::<RsNode>::new(RsNode::from(node.clone()));
    let location = Location::from_psi_element(db, ContextElement::Node(element.clone()))?;
    let context = ConfigurationContext::new(db, Some(location), None, Vec::new());
    let mut configuration = CompositeCargoRunConfigurationProducer::new()
        .find_or_create_configuration_from_context(&context)?
        .configuration;
    configuration.profile = profile.map(str::to_owned);
    let arguments = configuration.cargo_arguments()?;
    let (cargo_args, executable_args) = match arguments.iter().position(|it| it == "--") {
        Some(index) => (arguments[..index].to_vec(), arguments[index + 1..].to_vec()),
        None => (arguments, Vec::new()),
    };
    let cwd = configuration.working_directory.clone().or_else(|| {
        let path = db.file_path(element.file_id()?)?;
        Some(Utf8PathBuf::from(path.as_local()?.parent()?))
    })?;
    let workspace_root = db.cargo_projects().and_then(|projects| {
        let path = db.file_path(element.file_id()?)?;
        let project = projects.find_project_for_file(&path)?;
        let root = project.workspace_root_dir()?;
        Some(Utf8PathBuf::from(root.as_local()?))
    });
    let target = AnyRsElement::from_psi_node(element.clone())
        .and_then(|element| navigation_target(db, &element))?;
    let location = crate::convert::location_link(db, None, &target).ok()?;
    Some(Runnable {
        label: configuration.name.clone(),
        location: Some(location),
        args: RunnableArgs::Cargo(CargoRunnableArgs {
            environment: configuration.env.envs.clone(),
            cwd,
            override_cargo: None,
            workspace_root,
            cargo_args,
            executable_args,
        }),
    })
}
