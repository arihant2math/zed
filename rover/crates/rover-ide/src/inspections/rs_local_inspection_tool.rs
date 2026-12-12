//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsLocalInspectionTool.kt

use std::sync::{Arc, OnceLock};

use parking_lot::Mutex;

use rover_base::ids::{FileId, TreeId};
use rover_base::openapiext::is_unit_test_mode;
use rover_base::text::TextRange;
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_core::crate_::CrateGraphServiceExt;
use rover_core::injected::InjectedFile;
use rover_core::macros::rs_expanded_element::{
    RsExpandedElementPsiElementExt, RsExpandedElementRsPossibleMacroCallExt,
    RsExpandedElementSyntaxTokenExt,
};
use rover_core::psi::attr_cache::AttrCache;
use rover_core::psi::element::{PsiElement, PsiNode, PsiNodeRepr, RsNode};
use rover_core::psi::ext::{CfgUtilsExt, RsPossibleMacroCall};
use rover_core::psi::ext::{PsiElementExt, RsElementExt};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::resolve2::find_file_inclusion_points_for;
use rover_db::RoverDb;
use rover_db::index::SourceRootKind;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken, TreeOrigin};
use rover_syntax::token_type::{RS_COMMENTS, RS_DOC_COMMENTS};
use rustc_hash::FxHashMap;

use crate::framework::annotator::{
    AnnotationSession, HighlightSeverity, LocalInspection, MacroExpansionMapper, ProblemDescriptor,
};

pub use crate::framework::annotator::RsProblemsHolder;

/// IntelliJ-Rust's `RsLocalInspectionTool`: an inspection of Rust files.
///
/// [`RsLocalInspectionTool::visit`] is called for every element of the files the inspection is
/// applicable to, see [`RsLocalInspectionTool::is_syntax_only`].
pub trait RsLocalInspectionTool: Send + Sync {
    /// The identifier of the inspection, the name of the inspection type without the
    /// `Inspection` suffix (e.g. `RsDoubleNeg`), used to suppress it.
    fn short_name(&self) -> &'static str;

    fn display_name(&self) -> String;

    /// The severity of the problems reported as
    /// [`ProblemHighlightType::GenericErrorOrWarning`](crate::framework::ProblemHighlightType::GenericErrorOrWarning).
    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Warning
    }

    fn is_enabled_by_default(&self) -> bool {
        true
    }

    /// Syntax-only inspections are applicable to any [`RsFile`].
    ///
    /// Other inspections only analyze files that:
    /// - belong to a workspace
    /// - are included in the module tree, i.e. have a crate root
    /// - are not disabled with a `cfg` attribute
    /// - belong to a project with a configured and valid Rust toolchain
    fn is_syntax_only(&self) -> bool {
        false
    }

    /// Inspects one element of an applicable file, IntelliJ-Rust's `buildVisitor`.
    fn visit(&self, _db: &RoverDb, _element: &SyntaxElement, _holder: &mut RsProblemsHolder<'_>) {}

    /// Inspects an applicable file as a whole, IntelliJ's `checkFile`.
    fn check_file(
        &self,
        _db: &RoverDb,
        _file: &RsFile,
        _is_on_the_fly: bool,
    ) -> Vec<ProblemDescriptor> {
        Vec::new()
    }
}

impl<T: RsLocalInspectionTool> LocalInspection for T {
    fn short_name(&self) -> &'static str {
        RsLocalInspectionTool::short_name(self)
    }

    fn display_name(&self) -> String {
        RsLocalInspectionTool::display_name(self)
    }

    fn default_severity(&self) -> HighlightSeverity {
        RsLocalInspectionTool::default_severity(self)
    }

    fn is_enabled_by_default(&self) -> bool {
        RsLocalInspectionTool::is_enabled_by_default(self)
    }

    fn is_syntax_only(&self) -> bool {
        RsLocalInspectionTool::is_syntax_only(self)
    }

    /// Visits the element if its file is applicable, see [`is_applicable_to`]; on the root of
    /// the file, also registers the problems found by [`RsLocalInspectionTool::check_file`].
    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        let Some(file) = RsFile::from_file_id(db, holder.file_id()) else {
            return;
        };
        if !RsLocalInspectionTool::is_syntax_only(self)
            && !holder.is_file_applicable(|| is_applicable_to(db, &file))
        {
            return;
        }
        RsLocalInspectionTool::visit(self, db, element, holder);
        if element.as_node().is_some_and(|node| node.is_root()) {
            let problems = self.check_file(db, &file, holder.is_on_the_fly());
            for problem in problems {
                holder.holder.register_problem(problem);
            }
        }
    }
}

/// Whether inspections that are not syntax-only apply to `file`.
fn is_applicable_to(db: &RoverDb, file: &RsFile) -> bool {
    if !is_deeply_enabled_by_cfg(db, file) {
        return false;
    }
    if is_unit_test_mode() {
        return true;
    }
    file.cargo_workspace(db).is_some()
        && file.crate_root(db).is_some()
        && db
            .try_service::<RustProjectSettingsService>()
            .is_some_and(|settings| settings.toolchain().is_some())
}

/// Whether the file is not disabled by `cfg` in any of its parent modules, `RsFile.isDeeplyEnabledByCfg`.
fn is_deeply_enabled_by_cfg(db: &RoverDb, file: &RsFile) -> bool {
    match file.original_file(db) {
        RsFileBase::File(original) if original != *file => {
            return is_deeply_enabled_by_cfg(db, &original);
        }
        RsFileBase::CodeFragment(_) => return true,
        RsFileBase::File(_) => {}
    }
    let origin = match file.psi_node().repr() {
        PsiNodeRepr::Stub { file_id, .. } => TreeOrigin::Physical(*file_id),
        PsiNodeRepr::Ast(node) => node.syntax().origin().clone(),
    };
    if let TreeOrigin::Doctest { host_file, .. } = origin {
        return RsFile::from_file_id(db, host_file)
            .is_none_or(|host| is_deeply_enabled_by_cfg(db, &host));
    }
    let Some(file_id) = origin.file_id() else {
        return file
            .psi()
            .context(db)
            .and_then(|context| context.containing_rs_file_skipping_code_fragments(db))
            .filter(|context_file| context_file != file)
            .is_none_or(|context_file| is_deeply_enabled_by_cfg(db, &context_file));
    };
    if db.source_root(file_id) == SourceRootKind::MacroExpansion {
        return true;
    }
    let inclusion_points = find_file_inclusion_points_for(db, file);
    let Some(picked) = inclusion_points
        .iter()
        .min_by_key(|point| point.mod_data.crate_)
    else {
        return true;
    };
    let crate_graph = db.crate_graph();
    if crate_graph
        .find_crate_by_id(db, picked.mod_data.crate_)
        .is_none()
    {
        return true;
    }
    picked.mod_data.is_deeply_enabled_by_cfg()
}

/// Whether the element a doctest is injected into exists after `cfg` evaluation: the doctests of
/// cfg-disabled items are not compiled. A doc comment in the body of a macro call exists if the
/// item it documents is expanded into an existing item.
fn injection_host_exists(db: &RoverDb, injected: &InjectedFile) -> bool {
    let host = injected.host();
    if !PsiNode::new(RsNode::from(host.clone())).exists_after_expansion(db) {
        return false;
    }
    let Some(documented) = host
        .ancestors()
        .find(|it| RS_DOC_COMMENTS.contains(it.kind()))
        .and_then(|doc_comment| documented_token(&doc_comment))
    else {
        return true;
    };
    match documented.find_expansion_elements(db, &AttrCache::NoCache) {
        Some(leaves) if !leaves.is_empty() => leaves.iter().any(|leaf| {
            leaf.parent()
                .is_some_and(|parent| PsiNode::new(RsNode::from(parent)).exists_after_expansion(db))
        }),
        _ => true,
    }
}

/// The first token after `doc_comment` that is not whitespace or a comment: the start of the
/// documented item.
fn documented_token(doc_comment: &SyntaxNode) -> Option<SyntaxToken> {
    let end = doc_comment.text_range().end();
    doc_comment
        .parent()?
        .descendants_with_tokens()
        .filter_map(SyntaxElement::into_token)
        .find(|token| {
            token.text_range().start() >= end
                && token.kind() != SyntaxKind::WHITE_SPACE.raw()
                && !RS_COMMENTS.contains(token.kind())
        })
}

/// Maps problems found in macro expansions back to the macro calls, the `existsAfterExpansion`
/// and `findCorrespondingElementAndRangeExpandedFrom` logic of `RsProblemsHolder`.
///
/// Nothing exists in a file that is only included by `mod` declarations disabled by `cfg`, nor in
/// the doctests of cfg-disabled items: the compiler never sees them.
#[derive(Debug)]
pub struct RsMacroExpansionMapper {
    file_id: FileId,
    is_file_enabled_by_cfg: OnceLock<bool>,
    is_doctest_enabled: Mutex<FxHashMap<TreeId, bool>>,
}

impl RsMacroExpansionMapper {
    pub fn new(file_id: FileId) -> RsMacroExpansionMapper {
        RsMacroExpansionMapper {
            file_id,
            is_file_enabled_by_cfg: OnceLock::new(),
            is_doctest_enabled: Mutex::default(),
        }
    }

    fn is_file_enabled_by_cfg(&self, db: &RoverDb) -> bool {
        *self.is_file_enabled_by_cfg.get_or_init(|| {
            RsFile::from_file_id(db, self.file_id)
                .is_none_or(|file| is_deeply_enabled_by_cfg(db, &file))
        })
    }

    /// Whether `element` is not part of a doctest of a cfg-disabled item.
    fn is_doctest_enabled(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        let PsiNodeRepr::Ast(node) = element.repr() else {
            return true;
        };
        let root = node.syntax().root();
        if let Some(&enabled) = self.is_doctest_enabled.lock().get(&root.tree_id()) {
            return enabled;
        }
        let enabled = InjectedFile::of_root(&root)
            .is_none_or(|injected| injection_host_exists(db, &injected));
        self.is_doctest_enabled
            .lock()
            .insert(root.tree_id(), enabled);
        enabled
    }
}

impl MacroExpansionMapper for RsMacroExpansionMapper {
    fn exists_after_expansion(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        self.is_file_enabled_by_cfg(db)
            && element.exists_after_expansion(db)
            && self.is_doctest_enabled(db, element)
    }

    fn map_to_macro_call(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
        range_in_element: TextRange,
    ) -> Option<(PsiNode<RsNode>, TextRange)> {
        let macro_call = element.find_macro_call_expanded_from_non_recursive(db)?;
        let leaf = element.find_element_expanded_from(db, true)?;
        let source_range = macro_call
            .map_range_from_expansion_to_call_body(
                db,
                range_in_element + element.text_range().start(),
            )
            .into_iter()
            .exactly_one()?;
        let source = leaf
            .parent_ancestors()
            .find(|it| it.text_range().contains_range(source_range))?;
        let start = source.text_range().start();
        Some((PsiNode::new(RsNode::from(source)), source_range - start))
    }

    fn macro_call_path(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> Option<PsiNode<RsNode>> {
        let call = element.find_macro_call_expanded_from_non_recursive(db)?;
        Some(call.path(db)?.upcast())
    }
}

/// The annotation session of a file with macro expansions mapped to the macro calls.
pub fn rs_annotation_session(file_id: FileId) -> AnnotationSession {
    AnnotationSession::new(file_id)
        .with_expansion_mapper(Arc::new(RsMacroExpansionMapper::new(file_id)))
}

trait ExactlyOne: Iterator + Sized {
    fn exactly_one(mut self) -> Option<Self::Item> {
        let first = self.next()?;
        self.next().is_none().then_some(first)
    }
}

impl<I: Iterator> ExactlyOne for I {}
