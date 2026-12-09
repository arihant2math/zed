//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/filters/RsBacktraceFilter.kt

use std::sync::{Arc, LazyLock};

use regex::Regex;
use rover_base::text::TextSize;
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{CargoWorkspace, PackageOrigin};
use rover_core::psi::element::{AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::RsNameIdentifierOwner;
use rover_core::resolve::resolve_string_path;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsAlias, RsConstParameter, RsConstant, RsEnumItem, RsEnumVariant, RsExternCrateItem,
    RsFunction, RsLabelDecl, RsLifetime, RsLifetimeParameter, RsMacro, RsMacro2, RsMacroBinding,
    RsModDeclItem, RsModItem, RsNamedFieldDecl, RsPatBinding, RsSelfParameter, RsStructItem,
    RsTraitAlias, RsTraitItem, RsTypeAlias, RsTypeParameter,
};

use super::filter_utils::FilterUtils;
use super::regexp_file_link_filter::file_position_re;
use super::{Filter, FilterResult, FilterResultItem, HyperlinkInfo, RegexpFileLinkFilter};

static FUNCTION_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\s*\d+:\s+(?:0x[a-f0-9]+ - )?)(.+?)(::h[0-9a-f]+)?$")
        .expect("invariant: valid regex")
});

/// Adds features to stack backtraces:
/// - Wrap function calls into hyperlinks to source code.
/// - Turn source code links into hyperlinks.
/// - Dims function hash codes to reduce noise.
#[derive(Default)]
pub struct RsBacktraceFilter {
    cargo_project_dir: Option<VfsPath>,
    workspace: Option<CargoWorkspace>,
}

impl RsBacktraceFilter {
    pub const LINE_REGEX: &'static str = concat!(r"\s+at ", file_position_re!());

    pub fn new(
        cargo_project_dir: Option<VfsPath>,
        workspace: Option<CargoWorkspace>,
    ) -> RsBacktraceFilter {
        RsBacktraceFilter {
            cargo_project_dir,
            workspace,
        }
    }

    fn backtrace_item_filters(&self, db: &RoverDb) -> Vec<RsBacktraceItemFilter> {
        if self.workspace.is_none() {
            let filters: Vec<_> = all_cargo_projects(db)
                .iter()
                .filter_map(|it| it.workspace().cloned())
                .map(|it| RsBacktraceItemFilter::new(Some(it)))
                .collect();
            if !filters.is_empty() {
                return filters;
            }
        }
        vec![RsBacktraceItemFilter::new(self.workspace.clone())]
    }

    fn source_link_filters(&self, db: &RoverDb) -> Vec<RegexpFileLinkFilter> {
        match &self.cargo_project_dir {
            None => all_cargo_projects(db)
                .iter()
                .filter_map(|it| it.root_dir())
                .map(|it| RegexpFileLinkFilter::new(it, Self::LINE_REGEX))
                .collect(),
            Some(dir) => vec![RegexpFileLinkFilter::new(dir.clone(), Self::LINE_REGEX)],
        }
    }
}

impl Filter for RsBacktraceFilter {
    fn apply_filter(&self, db: &RoverDb, line: &str, entire_length: usize) -> Option<FilterResult> {
        self.backtrace_item_filters(db)
            .iter()
            .find_map(|it| it.apply_filter(db, line, entire_length))
            .or_else(|| {
                self.source_link_filters(db)
                    .iter()
                    .find_map(|it| it.apply_filter(db, line, entire_length))
            })
    }
}

fn all_cargo_projects(db: &RoverDb) -> Vec<Arc<CargoProject>> {
    db.cargo_projects()
        .map(|it| it.all_projects())
        .unwrap_or_default()
}

/// Adds hyperlinks to function names in backtraces.
pub struct RsBacktraceItemFilter {
    pub workspace: Option<CargoWorkspace>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BacktraceRecord {
    pub header: String,
    pub function_name: String,
    pub function_hash: Option<String>,
}

impl RsBacktraceItemFilter {
    /// The key of the text attributes used to dim function hashes.
    pub const DIMMED_TEXT: &'static str = "org.rust.DIMMED_TEXT";
    pub const SKIP_PREFIXES: [&'static str; 5] = [
        "std::rt::lang_start",
        "std::panicking",
        "std::sys::backtrace",
        "std::sys::imp::backtrace",
        "core::panicking",
    ];

    pub fn new(workspace: Option<CargoWorkspace>) -> RsBacktraceItemFilter {
        RsBacktraceItemFilter { workspace }
    }

    pub fn parse_backtrace_record(line: &str) -> Option<BacktraceRecord> {
        let captures = FUNCTION_PATTERN.captures(strip_line_terminator(line))?;
        Some(BacktraceRecord {
            header: captures.get(1)?.as_str().to_owned(),
            function_name: captures.get(2)?.as_str().to_owned(),
            function_hash: captures.get(3).map(|it| it.as_str().to_owned()),
        })
    }

    fn extract_fn_hyperlink(
        &self,
        db: &RoverDb,
        func_name: &str,
        start: usize,
        end: usize,
    ) -> Option<FilterResultItem> {
        let workspace = self.workspace.as_ref()?;
        let (element, package) = resolve_string_path(db, func_name, workspace, None)?;
        let file_id = element.psi().file_id()?;
        let offset = text_offset(db, &element);
        let line = db.line_index(file_id)?.line_col(offset)?.line;
        let file = db.vfs().path(file_id)?;
        let link = HyperlinkInfo::OpenFile {
            file,
            line,
            column: 0,
        };
        Some(FilterResultItem::new(
            start,
            end,
            Some(link),
            package.origin() != PackageOrigin::Workspace,
        ))
    }
}

/// Strips the final line terminator, which `$` of the Java regex engine matches before.
fn strip_line_terminator(line: &str) -> &str {
    line.strip_suffix("\r\n")
        .or_else(|| line.strip_suffix(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}']))
        .unwrap_or(line)
}

/// The offset of the name identifier of `element`, or the start of the element if it has none.
fn text_offset(db: &RoverDb, element: &AnyRsNamedElement) -> TextSize {
    let psi = element.psi();
    macro_rules! name_identifier_owners {
        ($($node:ty),+ $(,)?) => {
            $(
                if let Some(owner) = PsiNode::<$node>::from_psi_node(psi.clone()) {
                    return owner.text_offset(db);
                }
            )+
        };
    }
    name_identifier_owners!(
        RsLifetime,
        RsSelfParameter,
        RsLifetimeParameter,
        RsTypeParameter,
        RsConstParameter,
        RsFunction,
        RsPatBinding,
        RsConstant,
        RsAlias,
        RsExternCrateItem,
        RsModItem,
        RsModDeclItem,
        RsStructItem,
        RsEnumItem,
        RsEnumVariant,
        RsNamedFieldDecl,
        RsTraitItem,
        RsTraitAlias,
        RsTypeAlias,
        RsLabelDecl,
        RsMacro,
        RsMacroBinding,
        RsMacro2,
    );
    psi.text_range().start()
}

impl Filter for RsBacktraceItemFilter {
    fn apply_filter(&self, db: &RoverDb, line: &str, entire_length: usize) -> Option<FilterResult> {
        let record = Self::parse_backtrace_record(line)?;
        let normalized_name = FilterUtils::normalize_function_path(&record.function_name);
        let mut result_items = Vec::with_capacity(2);

        let function_start = entire_length.saturating_sub(line.len()) + record.header.len();
        let function_end = function_start + record.function_name.len();
        if !Self::SKIP_PREFIXES
            .iter()
            .any(|it| normalized_name.starts_with(it))
        {
            result_items.extend(self.extract_fn_hyperlink(
                db,
                &normalized_name,
                function_start,
                function_end,
            ));
        }

        if let Some(hash) = &record.function_hash {
            result_items.push(FilterResultItem::with_attributes(
                function_end,
                function_end + hash.len(),
                None,
                Self::DIMMED_TEXT,
            ));
        }

        Some(FilterResult::new(result_items))
    }
}
