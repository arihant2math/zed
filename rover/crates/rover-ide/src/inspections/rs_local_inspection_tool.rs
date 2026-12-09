//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsLocalInspectionTool.kt

use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::{HighlightSeverity, LocalInspection, ProblemDescriptor};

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
        todo!()
    }
}

fn is_applicable_to(db: &RoverDb, file: &RsFile, is_syntax_only: bool) -> bool {
    todo!()
}
