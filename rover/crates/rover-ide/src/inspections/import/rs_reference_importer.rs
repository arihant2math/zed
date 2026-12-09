//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/import/RsReferenceImporter.kt

use parking_lot::RwLock;
use rover_base::settings::RsCodeInsightSettings;
use rover_base::text::TextSize;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::RsReferenceElement;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsMethodCall, RsPath};
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::find_element_at;
use crate::framework::{ActionContext, Editor};
use crate::inspections::import::auto_import_fix::{AutoImportFix, Context};
use crate::inspections::rs_unresolved_reference_inspection::{
    RsUnresolvedReferenceInspection, RsUnresolvedReferenceInspectionExt,
};
use crate::utils::import::ImportUtilsImportCandidateExt;

/// Imports the item an unresolved reference at the caret refers to, if there is only one
/// candidate, IntelliJ-Rust's `ReferenceImporter`.
pub struct RsReferenceImporter;

/// The import computed by [`RsReferenceImporter::compute_auto_import_at_offset`]. Applying it
/// returns whether the import was done.
pub type AutoImportAction = Box<dyn FnOnce(&mut ActionContext<'_>) -> bool>;

impl RsReferenceImporter {
    pub fn auto_import_reference_at_cursor(
        &self,
        _db: &RoverDb,
        _editor: &Editor,
        _file: &RsFileBase,
    ) -> bool {
        false
    }

    /// The import of the only candidate for the reference at `offset`, `None` if the reference
    /// is resolved, ignored, or has no or several candidates.
    pub fn compute_auto_import_at_offset(
        &self,
        db: &RoverDb,
        file: &RsFileBase,
        offset: TextSize,
        allow_caret_near_reference: bool,
    ) -> Option<AutoImportAction> {
        let _ = allow_caret_near_reference;
        let element = find_reference_element_at(db, file, offset)?;

        let context = match &element {
            ReferenceElement::Path(path) => {
                RsUnresolvedReferenceInspection::process_path(db, path)?.context
            }
            ReferenceElement::MethodCall(method_call) => {
                AutoImportFix::find_applicable_context_rs_method_call(db, method_call)
            }
        };
        let candidate = single_candidate(context?)?;

        let element = element.into_any_element()?;
        if element.should_ignore_unresolved_reference(db) {
            return None;
        }

        Some(Box::new(move |ctx: &mut ActionContext<'_>| {
            let db = ctx.db;
            let mut syntax_editor = SyntaxEditor::new(element.syntax(db).root());
            candidate.import(db, &mut syntax_editor, &element);
            if let Err(error) = ctx
                .add_syntax_edit(syntax_editor)
                .and_then(|()| ctx.commit())
            {
                tracing::error!("cannot import {}: {error}", candidate.info.use_path());
            }
            true
        }))
    }

    pub fn is_add_unambiguous_imports_on_the_fly_enabled(
        &self,
        db: &RoverDb,
        file: &RsFileBase,
    ) -> bool {
        file.as_file().is_some()
            && db
                .service::<RwLock<RsCodeInsightSettings>>()
                .read()
                .add_unambiguous_imports_on_the_fly
    }
}

enum ReferenceElement {
    Path(PsiNode<RsPath>),
    MethodCall(PsiNode<RsMethodCall>),
}

impl ReferenceElement {
    fn into_any_element(self) -> Option<AnyRsElement> {
        match self {
            ReferenceElement::Path(path) => AnyRsElement::from_psi_node(path.psi()),
            ReferenceElement::MethodCall(call) => AnyRsElement::from_psi_node(call.psi()),
        }
    }
}

fn single_candidate(context: Context) -> Option<rover_core::import::ImportCandidate> {
    let mut candidates = context.candidates.into_iter();
    let candidate = candidates.next()?;
    candidates.next().is_none().then_some(candidate)
}

/// The path or the method call whose reference contains `offset`, IntelliJ's
/// `PsiFile.findReferenceAt` restricted to the elements the importer handles. `None` if the
/// reference at `offset` is of any other element.
fn find_reference_element_at(
    db: &RoverDb,
    file: &RsFileBase,
    offset: TextSize,
) -> Option<ReferenceElement> {
    let root = file.syntax(db);
    let token = find_element_at(&root, offset)?;
    token
        .parent_ancestors()
        .find_map(|node| reference_element_containing(db, &node, offset))
}

fn reference_element_containing(
    db: &RoverDb,
    node: &SyntaxNode,
    offset: TextSize,
) -> Option<ReferenceElement> {
    let element = match SyntaxKind::from_raw(node.kind())? {
        SyntaxKind::PATH => ReferenceElement::Path(PsiNode::new(RsPath::cast(node.clone())?)),
        SyntaxKind::METHOD_CALL => {
            ReferenceElement::MethodCall(PsiNode::new(RsMethodCall::cast(node.clone())?))
        }
        _ => return None,
    };
    let range = match &element {
        ReferenceElement::Path(path) => path.reference(db)?.range_in_element(db),
        ReferenceElement::MethodCall(call) => call.reference(db)?.range_in_element(db),
    };
    let offset_in_element = offset - node.text_range().start();
    (range.start() <= offset_in_element && offset_in_element <= range.end()).then_some(element)
}
