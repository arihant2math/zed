//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/paste/RsImportCopyPasteProcessor.kt

use rover_base::ids::CratePersistentId;
use rover_base::text::{TextRange, TextSize};
use rover_core::import::{ImportCandidate, ImportInfo};
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::ext::{AnyRsQualifiedNamedElement, RsElementExt, RsQualifiedNamedElement};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMethodCall, RsPatBinding, RsPath};
use rover_syntax::red::SyntaxNode;
use rustc_hash::FxHashMap;

use crate::framework::{Editor, RangeMarkerId};
use crate::inspections::import::Context as AutoImportContext;
use crate::typing::paste::{CopyPastePostProcessor, Transferable};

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
        todo!()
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
        caret_offset: TextSize,
        indented: &mut bool,
        values: &[RsTextBlockTransferableData],
    ) {
        todo!()
    }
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
        todo!()
    }
}

impl Processor for ImportingProcessor<'_> {
    fn process_path(&mut self, db: &RoverDb, path: &PsiNode<RsPath>) {
        todo!()
    }

    fn process_method_call(&mut self, db: &RoverDb, method_call: &PsiNode<RsMethodCall>) {
        todo!()
    }

    fn process_pat_binding(&mut self, db: &RoverDb, binding: &PsiNode<RsPatBinding>) {
        todo!()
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
        todo!()
    }
}

impl Processor for FqnMapProcessor {
    fn process_path(&mut self, db: &RoverDb, path: &PsiNode<RsPath>) {
        todo!()
    }

    fn process_method_call(&mut self, db: &RoverDb, method_call: &PsiNode<RsMethodCall>) {
        todo!()
    }

    fn process_pat_binding(&mut self, db: &RoverDb, binding: &PsiNode<RsPatBinding>) {
        todo!()
    }
}

/// The candidate of `ctx` importing `original_item`.
fn get_candidate(
    db: &RoverDb,
    ctx: Option<&AutoImportContext>,
    original_item: &QualifiedItemPath,
) -> Option<ImportCandidate> {
    todo!()
}

/// Records mapping between offsets (relative to copy/paste content range) and fully qualified
/// names of resolved items from paths and method calls.
fn create_fqn_map(db: &RoverDb, file: &RsFile, range: TextRange) -> ImportMap {
    todo!()
}

fn process_elements_in_range(
    db: &RoverDb,
    file: &RsFile,
    range: TextRange,
    processor: &mut dyn Processor,
) {
    todo!()
}

/// Converts an element to its end offset relative to the region starting at `import_offset`.
fn to_relative_end_offset(element: &SyntaxNode, import_offset: TextSize) -> RelativeEndOffset {
    element.text_range().end() - import_offset
}
