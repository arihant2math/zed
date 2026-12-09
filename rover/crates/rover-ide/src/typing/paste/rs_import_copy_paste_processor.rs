//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/paste/RsImportCopyPasteProcessor.kt

use parking_lot::RwLock;
use rover_base::ids::{CratePersistentId, FileId};
use rover_base::settings::RsCodeInsightSettings;
use rover_base::text::{TextRange, TextSize};
use rover_core::import::{ImportCandidate, ImportInfo, LocalImportInfo, Type as ImportContextType};
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsQualifiedNamedElement, RsElementExt, RsItemsOwnerExt, RsPathExt, RsQualifiedNamedElement,
    RsReferenceElement,
};
use rover_core::psi::rs_file::RsFile;
use rover_core::types::extensions::ExtensionsPsiElementExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsMethodCall, RsPatBinding, RsPath};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken, WalkEvent};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashMap;

use crate::fixes::qualify_path_fix::QualifyPathFix;
use crate::framework::{ActionContext, Editor, RangeMarkerId};
use crate::inspections::import::{AutoImportFix, Context as AutoImportContext};
use crate::typing::paste::{CopyPastePostProcessor, Transferable};
use crate::utils::import::ImportUtilsImportCandidateExt;

/// Path of a single named element within the specified crate.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct QualifiedItemPath {
    pub crate_relative_path: String,
    pub crate_id: CratePersistentId,
}

impl QualifiedItemPath {
    pub fn new(crate_relative_path: String, crate_id: CratePersistentId) -> QualifiedItemPath {
        QualifiedItemPath {
            crate_relative_path,
            crate_id,
        }
    }

    pub fn matches(&self, db: &RoverDb, target: Option<&AnyRsQualifiedNamedElement>) -> bool {
        target.is_some_and(|target| {
            target.crate_relative_path(db).as_deref() == Some(self.crate_relative_path.as_str())
                && target.containing_crate(db).id() == Some(self.crate_id)
        })
    }
}

/// The end offset of an element that is a candidate for import after paste, relative to the
/// start of the copied range.
pub type RelativeEndOffset = TextSize;

/// Maps text ranges in a copy-pasted region to qualified paths that can be used to resolve
/// proper imports. The range offsets are relative to the start of the copy-pasted region.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImportMap {
    offset_to_fqn_map: FxHashMap<RelativeEndOffset, QualifiedItemPath>,
}

impl ImportMap {
    pub fn new(offset_to_fqn_map: FxHashMap<RelativeEndOffset, QualifiedItemPath>) -> ImportMap {
        ImportMap { offset_to_fqn_map }
    }

    pub fn element_to_fqn(
        &self,
        element: &SyntaxNode,
        import_offset: TextSize,
    ) -> Option<&QualifiedItemPath> {
        self.offset_to_fqn_map
            .get(&to_relative_end_offset(element, import_offset))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsTextBlockTransferableData {
    pub import_map: ImportMap,
}

impl RsTextBlockTransferableData {
    pub fn new(import_map: ImportMap) -> RsTextBlockTransferableData {
        RsTextBlockTransferableData { import_map }
    }
}

/// Records the items the copied paths, method calls and bindings refer to, and imports them (or
/// qualifies the paths) where the text is pasted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsImportCopyPasteProcessor;

impl CopyPastePostProcessor for RsImportCopyPasteProcessor {
    type Data = RsTextBlockTransferableData;

    fn collect_transferable_data(
        &self,
        db: &RoverDb,
        editor: &Editor,
        start_offsets: &[TextSize],
        end_offsets: &[TextSize],
    ) -> Vec<RsTextBlockTransferableData> {
        let Some(file) = RsFile::from_file_id(db, editor.file_id()) else {
            return Vec::new();
        };
        if !import_on_paste(db) {
            return Vec::new();
        }

        let ([start_offset], [end_offset]) = (start_offsets, end_offsets) else {
            return Vec::new();
        };
        if start_offset > end_offset {
            return Vec::new();
        }
        let range = TextRange::new(*start_offset, *end_offset);

        // If the whole file is copied, it's not useful to add imports
        if range == file.psi_node().text_range() {
            return Vec::new();
        }

        let map = create_fqn_map(db, &file, range);

        vec![RsTextBlockTransferableData::new(map)]
    }

    fn extract_transferable_data(
        &self,
        content: &Transferable,
    ) -> Vec<RsTextBlockTransferableData> {
        content
            .transfer_data::<RsTextBlockTransferableData>()
            .cloned()
            .into_iter()
            .collect()
    }

    fn process_transferable_data(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        bounds: RangeMarkerId,
        _caret_offset: TextSize,
        _indented: &mut bool,
        values: &[RsTextBlockTransferableData],
    ) {
        if !import_on_paste(db) {
            return;
        }

        if let Err(error) = editor.commit(db) {
            tracing::error!("cannot commit the document: {error}");
            return;
        }

        let Some(data) = values.first() else {
            return;
        };
        let Some(range) = editor.marker_range(bounds) else {
            return;
        };
        if find_import_context(db, editor.file_id(), range).is_none() {
            return;
        }

        let mut processor = ImportingProcessor::new(range.start(), &data.import_map);
        let Some(file) = RsFile::from_file_id(db, editor.file_id()) else {
            return;
        };
        process_elements_in_range(db, &file, range, &mut processor);

        let import_candidates = processor.import_candidates().to_vec();
        let qualify_markers: Vec<(RangeMarkerId, ImportInfo)> = processor
            .qualify_candidates()
            .iter()
            .map(|(path, import_info)| {
                (
                    editor.create_range_marker(path.text_range()),
                    import_info.clone(),
                )
            })
            .collect();

        // The candidates are applied one by one, each one seeing the previous changes, with the
        // elements to modify found again by their ranges in the updated file
        for candidate in &import_candidates {
            let Some(range) = editor.marker_range(bounds) else {
                break;
            };
            let Some(import_ctx) = find_import_context(db, editor.file_id(), range) else {
                break;
            };
            let mut syntax_editor = SyntaxEditor::new(import_ctx.syntax(db).root());
            candidate.import(db, &mut syntax_editor, &import_ctx);
            let mut ctx = ActionContext::new(db).with_editor(editor);
            if let Err(error) = ctx
                .add_syntax_edit(syntax_editor)
                .and_then(|()| ctx.commit())
            {
                tracing::error!("cannot import {}: {error}", candidate.info.use_path());
            }
        }
        for (marker, import_info) in &qualify_markers {
            if let Some(path_range) = editor.marker_range(*marker)
                && let Some(path) = find_path_at(db, editor.file_id(), path_range)
            {
                let mut ctx = ActionContext::new(db).with_editor(editor);
                QualifyPathFix::qualify(&mut ctx, &path, import_info);
                if let Err(error) = ctx.commit() {
                    tracing::error!("cannot qualify {}: {error}", import_info.use_path());
                }
            }
        }
        for (marker, _) in qualify_markers {
            editor.dispose_range_marker(marker);
        }
    }
}

fn import_on_paste(db: &RoverDb) -> bool {
    match db.try_service::<RwLock<RsCodeInsightSettings>>() {
        Some(settings) => settings.read().import_on_paste,
        None => RsCodeInsightSettings::default().import_on_paste,
    }
}

/// The first item of the module the pasted `range` is in, the context pasted items are
/// imported for.
fn find_import_context(db: &RoverDb, file_id: FileId, range: TextRange) -> Option<AnyRsElement> {
    let file = RsFile::from_file_id(db, file_id)?;
    let root = file.syntax_node(db).syntax().clone();
    let element = match find_common_parent(&root, range)? {
        SyntaxElement::Node(node) => node,
        SyntaxElement::Token(token) => token.parent()?,
    };
    let containing_mod = PsiNode::new(RsNode::from(element)).containing_mod_or_self(db)?;
    containing_mod.first_item(db)
}

/// The path with the range `range` in the file `file_id`.
fn find_path_at(db: &RoverDb, file_id: FileId, range: TextRange) -> Option<PsiNode<RsPath>> {
    let file = RsFile::from_file_id(db, file_id)?;
    let root = file.syntax_node(db).syntax().clone();
    let node = match root.covering_element(range) {
        SyntaxElement::Node(node) => node,
        SyntaxElement::Token(token) => token.parent()?,
    };
    node.ancestors()
        .take_while(|node| node.text_range() == range)
        .find_map(RsPath::cast)
        .map(PsiNode::new)
}

trait Processor {
    fn process_path(&mut self, db: &RoverDb, path: &PsiNode<RsPath>);
    fn process_method_call(&mut self, db: &RoverDb, method_call: &PsiNode<RsMethodCall>);
    fn process_pat_binding(&mut self, db: &RoverDb, binding: &PsiNode<RsPatBinding>);
}

struct ImportingProcessor<'a> {
    import_offset: TextSize,
    import_map: &'a ImportMap,
    import_candidates: Vec<ImportCandidate>,
    qualify_candidates: Vec<(PsiNode<RsPath>, ImportInfo)>,
}

impl<'a> ImportingProcessor<'a> {
    fn new(import_offset: TextSize, import_map: &'a ImportMap) -> ImportingProcessor<'a> {
        ImportingProcessor {
            import_offset,
            import_map,
            import_candidates: Vec::new(),
            qualify_candidates: Vec::new(),
        }
    }

    fn import_candidates(&self) -> &[ImportCandidate] {
        &self.import_candidates
    }

    fn qualify_candidates(&self) -> &[(PsiNode<RsPath>, ImportInfo)] {
        &self.qualify_candidates
    }

    fn handle_import(
        &mut self,
        db: &RoverDb,
        element: &AnyRsElement,
        get_ctx: impl FnOnce() -> Option<AutoImportContext>,
    ) {
        let import_map = self.import_map;
        let Some(import_map_candidate) =
            import_map.element_to_fqn(&element.syntax(db), self.import_offset)
        else {
            return;
        };
        let ctx = get_ctx();

        // Try to import with the "Auto import" context
        if let Some(candidate) = get_candidate(db, ctx.as_ref(), import_map_candidate) {
            self.import_candidates.push(candidate);
            return;
        }

        // If import was not successful, try to fully qualify the name
        let Some(path) = element.cast::<PsiNode<RsPath>>() else {
            return;
        };
        let Some(reference) = RsReferenceElement::reference(&path, db) else {
            return;
        };
        let resolved_targets = reference.multi_resolve(db);
        if resolved_targets.is_empty() {
            // No accessible path found, just fully qualify the path
            if Some(import_map_candidate.crate_id) == path.containing_crate(db).id() {
                let import_info = ImportInfo::LocalImportInfo(LocalImportInfo {
                    use_path: format!("crate{}", import_map_candidate.crate_relative_path),
                });
                self.qualify_candidates.push((path, import_info));
            }
        } else {
            let resolved_target = match resolved_targets.as_slice() {
                [target] => target.cast::<AnyRsQualifiedNamedElement>(),
                _ => None,
            };
            if import_map_candidate.matches(db, resolved_target.as_ref()) {
                return;
            }

            // Path resolves to something else than the original item
            let other_ctx =
                AutoImportFix::find_applicable_context_rs_path(db, &path, ImportContextType::Other);
            let Some(other_candidate) = get_candidate(db, other_ctx.as_ref(), import_map_candidate)
            else {
                return;
            };
            self.qualify_candidates.push((path, other_candidate.info));
        }
    }
}

impl Processor for ImportingProcessor<'_> {
    fn process_path(&mut self, db: &RoverDb, path: &PsiNode<RsPath>) {
        self.handle_import(db, &path.clone().into(), || {
            AutoImportFix::find_applicable_context_rs_path(db, path, ImportContextType::AutoImport)
        });
    }

    fn process_method_call(&mut self, db: &RoverDb, method_call: &PsiNode<RsMethodCall>) {
        self.handle_import(db, &method_call.clone().into(), || {
            AutoImportFix::find_applicable_context_rs_method_call(db, method_call)
        });
    }

    fn process_pat_binding(&mut self, db: &RoverDb, binding: &PsiNode<RsPatBinding>) {
        self.handle_import(db, &binding.clone().into(), || {
            AutoImportFix::find_applicable_context_rs_pat_binding(db, binding)
        });
    }
}

/// Records the qualified paths of the items resolved from the paths, method calls and bindings
/// of a copied range.
struct FqnMapProcessor {
    range: TextRange,
    fqn_map: FxHashMap<RelativeEndOffset, QualifiedItemPath>,
}

impl FqnMapProcessor {
    fn new(range: TextRange) -> FqnMapProcessor {
        FqnMapProcessor {
            range,
            fqn_map: FxHashMap::default(),
        }
    }

    fn store_mapping(
        &mut self,
        db: &RoverDb,
        element: &SyntaxNode,
        target: &AnyRsQualifiedNamedElement,
    ) {
        let Some(crate_relative_path) = target.crate_relative_path(db) else {
            return;
        };
        let Some(crate_id) = target.containing_crate(db).id() else {
            return;
        };
        self.fqn_map.insert(
            to_relative_end_offset(element, self.range.start()),
            QualifiedItemPath::new(crate_relative_path, crate_id),
        );
    }
}

impl Processor for FqnMapProcessor {
    fn process_path(&mut self, db: &RoverDb, path: &PsiNode<RsPath>) {
        // We only want to record the start of the path that can be imported (e.g. `a` in `a::b::c`).
        if path.qualifier(db).is_some() {
            return;
        }

        let target = RsReferenceElement::reference(path, db)
            .and_then(|reference| reference.resolve(db))
            .and_then(|target| target.cast::<AnyRsQualifiedNamedElement>());
        if let Some(target) = target {
            self.store_mapping(db, &path.syntax(db), &target);
        }
    }

    fn process_method_call(&mut self, db: &RoverDb, method_call: &PsiNode<RsMethodCall>) {
        let target = method_call.inference(db).and_then(|inference| {
            inference
                .get_resolved_method(method_call)
                .iter()
                .find_map(|method| method.source.implemented_trait(db))
        });
        if let Some(target) = target {
            self.store_mapping(db, &method_call.syntax(db), &target.element.into());
        }
    }

    fn process_pat_binding(&mut self, db: &RoverDb, binding: &PsiNode<RsPatBinding>) {
        let target = RsReferenceElement::reference(binding, db)
            .and_then(|reference| reference.resolve(db))
            .and_then(|target| target.cast::<AnyRsQualifiedNamedElement>());
        if let Some(target) = target {
            self.store_mapping(db, &binding.syntax(db), &target);
        }
    }
}

/// The candidate of `ctx` importing `original_item`.
fn get_candidate(
    db: &RoverDb,
    ctx: Option<&AutoImportContext>,
    original_item: &QualifiedItemPath,
) -> Option<ImportCandidate> {
    ctx?.candidates
        .iter()
        .find(|candidate| original_item.matches(db, Some(&candidate.item)))
        .cloned()
}

/// Records mapping between offsets (relative to copy/paste content range) and fully qualified
/// names of resolved items from paths and method calls.
fn create_fqn_map(db: &RoverDb, file: &RsFile, range: TextRange) -> ImportMap {
    let mut processor = FqnMapProcessor::new(range);
    process_elements_in_range(db, file, range, &mut processor);
    ImportMap::new(processor.fqn_map)
}

fn process_elements_in_range(
    db: &RoverDb,
    file: &RsFile,
    range: TextRange,
    processor: &mut dyn Processor,
) {
    let root = file.syntax_node(db).syntax().clone();
    for element in elements_in_range(&root, range) {
        if let Some(path) = RsPath::cast(element.clone()) {
            processor.process_path(db, &PsiNode::new(path));
        } else if let Some(method_call) = RsMethodCall::cast(element.clone()) {
            processor.process_method_call(db, &PsiNode::new(method_call));
        } else if let Some(binding) = RsPatBinding::cast(element) {
            processor.process_pat_binding(db, &PsiNode::new(binding));
        }
    }
}

/// The nodes of `root` inside `range`, children before their parents, followed by the smallest
/// node containing the range.
fn elements_in_range(root: &SyntaxNode, range: TextRange) -> Vec<SyntaxNode> {
    let Some(SyntaxElement::Node(common_parent)) = find_common_parent(root, range) else {
        return Vec::new();
    };
    let mut elements: Vec<SyntaxNode> = common_parent
        .preorder()
        .filter_map(|event| match event {
            WalkEvent::Leave(node)
                if node != common_parent && range.contains_range(node.text_range()) =>
            {
                Some(node)
            }
            _ => None,
        })
        .collect();
    elements.push(common_parent);
    elements
}

/// The largest element with the smallest range containing `range`.
fn find_common_parent(root: &SyntaxNode, range: TextRange) -> Option<SyntaxElement> {
    if range.is_empty() {
        return None;
    }
    let left = token_at(root, range.start())?;
    let right = token_at(root, range.end() - TextSize::from(1))?;
    let mut common_parent: SyntaxElement = if left == right {
        left.into()
    } else {
        left.parent_ancestors()
            .find(|node| node.text_range().contains_range(right.text_range()))?
            .into()
    };
    while let Some(parent) = common_parent.parent()
        && parent.text_range() == common_parent.text_range()
    {
        common_parent = parent.into();
    }
    Some(common_parent)
}

fn token_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    root.token_at_offset(offset).right_biased()
}

/// Converts an element to its end offset relative to the region starting at `import_offset`.
fn to_relative_end_offset(element: &SyntaxNode, import_offset: TextSize) -> RelativeEndOffset {
    element.text_range().end() - import_offset
}
