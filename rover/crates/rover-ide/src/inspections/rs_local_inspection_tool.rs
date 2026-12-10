//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsLocalInspectionTool.kt

use rover_base::openapiext::is_unit_test_mode;
use rover_base::text::TextRange;
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_core::crate_::CrateGraphServiceExt;
use rover_core::macros::rs_expanded_element::{
    RsExpandedElementPsiElementExt, RsExpandedElementRsPossibleMacroCallExt,
};
use rover_core::psi::element::{PsiElement, PsiNode, PsiNodeRepr, RsNode};
use rover_core::psi::ext::{CfgUtilsExt, RsPossibleMacroCall};
use rover_core::psi::ext::{PsiElementExt, RsElementExt};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::resolve2::find_file_inclusion_points_for;
use rover_db::RoverDb;
use rover_db::index::SourceRootKind;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::{SyntaxElement, TreeOrigin};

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

/// Maps problems found in macro expansions back to the macro calls, the `existsAfterExpansion`
/// and `findCorrespondingElementAndRangeExpandedFrom` logic of `RsProblemsHolder`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsMacroExpansionMapper;

impl MacroExpansionMapper for RsMacroExpansionMapper {
    fn exists_after_expansion(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        element.exists_after_expansion(db)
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
pub fn rs_annotation_session(file_id: rover_base::ids::FileId) -> AnnotationSession {
    AnnotationSession::new(file_id)
        .with_expansion_mapper(std::sync::Arc::new(RsMacroExpansionMapper))
}

trait ExactlyOne: Iterator + Sized {
    fn exactly_one(mut self) -> Option<Self::Item> {
        let first = self.next()?;
        self.next().is_none().then_some(first)
    }
}

impl<I: Iterator> ExactlyOne for I {}
