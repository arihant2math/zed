//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsExternalLinterUtils.kt

use std::sync::{Arc, LazyLock, OnceLock};
use std::time::Instant;

use camino::{Utf8Path, Utf8PathBuf};
use parking_lot::Mutex;
use regex::Regex;
use rover_base::cancel::{CancellationSource, CancellationToken};
use rover_base::constants::ERROR_INDEX_URL;
use rover_base::notifications::LoggingNotificationSink;
use rover_base::openapiext::is_unit_test_mode;
use rover_base::stdext::utils::UtilsStrExt;
use rover_base::text::{LineIndex, TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::{CargoProject, CargoProjectsService};
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::toolchain::impl_::rustc_message::{
    Applicability, CargoTopMessage, RustcMessage, RustcSpan,
};
use rover_cargo::toolchain::rs_toolchain_base::RsToolchainBase;
use rover_cargo::toolchain::tools::cargo::{
    CargoCheckArgs, CargoExt, CargoProjectContext, CargoProjectInfo,
};
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::rs_element::RsElementExt;
use rover_core::psi::rs_file::RsFile;
use rover_db::events::FilesChanged;
use rover_db::{Deps, ProjectCache, RoverDb};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxToken;
use serde_json::Value;

use crate::fixes::ApplySuggestionFix;
use crate::framework::action::{LocalQuickFix, find_element_at};
use crate::framework::annotator::{Annotation, HighlightSeverity, ProblemHighlightType};
use crate::inspections::lints::{RsLint, RsSuppressQuickFix};

/// The lazily computed result of an external linter run: forcing it runs the linter, out of
/// any database snapshot.
pub type RsExternalLinterLazyResult = Arc<
    LazyLock<
        Option<RsExternalLinterResult>,
        Box<dyn FnOnce() -> Option<RsExternalLinterResult> + Send>,
    >,
>;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsExternalLinterUtils;

impl RsExternalLinterUtils {
    /// The description of external linter annotations in unit tests, where real messages are
    /// out of our control.
    pub const TEST_MESSAGE: &'static str = "RsExternalLint";

    /// Returns (and caches if absent) the lazily computed messages of the external linter. The
    /// cache is dropped on any PSI change; the result is computed out of any snapshot, so it may
    /// already be outdated: check that the PSI did not change before applying it.
    pub fn check_lazily(
        db: &RoverDb,
        toolchain: Arc<dyn RsToolchainBase>,
        owner: CancellationToken,
        working_directory: &Utf8Path,
        args: CargoCheckArgs,
    ) -> RsExternalLinterLazyResult {
        let key = LinterCacheKey {
            toolchain_location: toolchain.location().to_owned(),
            working_directory: working_directory.to_owned(),
            args: args.clone(),
        };
        let context = LinterProjectContext::new(db);
        let working_directory = working_directory.to_owned();
        EXTERNAL_LINTER_LAZY_RESULT_CACHE.get_or_put(db, key, move || {
            // The linter runs out of any database snapshot, the first time the result is
            // forced, while the cache entry is created (and so tied to the PSI modification
            // stamp) right now.
            let check: Box<dyn FnOnce() -> Option<RsExternalLinterResult> + Send> =
                Box::new(move || check(&toolchain, &context, &owner, &working_directory, &args));
            Arc::new(LazyLock::new(check))
        })
    }
}

fn check(
    toolchain: &Arc<dyn RsToolchainBase>,
    context: &LinterProjectContext,
    owner: &CancellationToken,
    working_directory: &Utf8Path,
    args: &CargoCheckArgs,
) -> Option<RsExternalLinterResult> {
    let started = Instant::now();
    let output = toolchain
        .cargo_or_wrapper(Some(working_directory))
        .check_project(context, owner, args, &LoggingNotificationSink)
        .inspect_err(|error| tracing::error!("{error}"))
        .ok()?;
    let execution_time = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    if output.is_cancelled {
        return None;
    }
    let lines: Vec<String> = output
        .stdout_lines()
        .into_iter()
        .map(str::to_owned)
        .collect();
    Some(RsExternalLinterResult::new(&lines, execution_time))
}

/// The Cargo project state the linter command line depends on, detached from the database.
struct LinterProjectContext {
    service: Option<Arc<dyn CargoProjectsService>>,
    vfs: Arc<rover_base::vfs::Vfs>,
    use_offline: bool,
}

impl LinterProjectContext {
    fn new(db: &RoverDb) -> LinterProjectContext {
        LinterProjectContext {
            service: db.cargo_projects(),
            vfs: db.vfs().clone(),
            use_offline: db
                .try_service::<RustProjectSettingsService>()
                .is_some_and(|settings| settings.use_offline()),
        }
    }

    fn find_project(
        &self,
        additional_args: &[String],
        working_directory: Option<&Utf8Path>,
    ) -> Option<Arc<CargoProject>> {
        let service = self.service.as_ref()?;
        let all_projects = service.all_projects();
        if let [single] = all_projects.as_slice() {
            return Some(single.clone());
        }
        let manifest_dir = additional_args
            .iter()
            .position(|it| it == "--manifest-path")
            .and_then(|index| additional_args.get(index + 1))
            .and_then(|path| Utf8Path::new(path).parent());
        manifest_dir
            .into_iter()
            .chain(working_directory)
            .find_map(|dir| {
                let file = self.vfs.find_file(&VfsPath::new_local(dir))?.path();
                service.find_project_for_file(&file)
            })
    }
}

impl CargoProjectContext for LinterProjectContext {
    fn find_cargo_project(
        &self,
        additional_args: &[String],
        working_directory: Option<&Utf8Path>,
    ) -> Option<CargoProjectInfo> {
        let project = self.find_project(additional_args, working_directory)?;
        Some(CargoProjectInfo {
            workspace: project.workspace().cloned(),
            rustc_version: project.rustc_info().and_then(|it| it.version.clone()),
        })
    }

    fn use_offline(&self) -> bool {
        self.use_offline
    }
}

/// The key of [`EXTERNAL_LINTER_LAZY_RESULT_CACHE`]: the linter results are Cargo
/// workspace-global, while the annotations are computed per file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct LinterCacheKey {
    toolchain_location: Utf8PathBuf,
    working_directory: Utf8PathBuf,
    args: CargoCheckArgs,
}

static EXTERNAL_LINTER_LAZY_RESULT_CACHE: LazyLock<
    ProjectCache<LinterCacheKey, RsExternalLinterLazyResult>,
> = LazyLock::new(|| ProjectCache::with_dependency("externalLinterLazyResultCache", Deps::PSI_ANY));

/// A token cancelled by the next change of a physical file.
pub fn create_disposable_on_any_psi_change(db: &RoverDb) -> CancellationToken {
    let notifier = db.service_or_register(|| Arc::new(AnyPsiChangeNotifier::default()));
    notifier.subscribed.get_or_init(|| {
        let notifier = notifier.clone();
        db.events()
            .subscribe(move |_: &FilesChanged| notifier.cancel_all())
    });
    let source = CancellationSource::new();
    let token = source.token();
    notifier.sources.lock().push(source);
    token
}

/// Cancels the tokens it handed out on the next change of a file.
#[derive(Default)]
struct AnyPsiChangeNotifier {
    sources: Mutex<Vec<CancellationSource>>,
    subscribed: OnceLock<rover_db::events::SubscriptionId>,
}

impl AnyPsiChangeNotifier {
    fn cancel_all(&self) {
        for source in std::mem::take(&mut *self.sources.lock()) {
            source.cancel();
        }
    }
}

pub trait RsExternalLinterUtilsExt {
    /// Adds the annotations of the external linter messages about `file`, a file of a workspace
    /// package, with the quick fix of a message if it is at least as applicable as
    /// `min_applicability`.
    fn add_highlights_for_file(
        &mut self,
        db: &RoverDb,
        file: &RsFile,
        annotation_result: &RsExternalLinterResult,
        min_applicability: Applicability,
    );
}

impl RsExternalLinterUtilsExt for Vec<Annotation> {
    fn add_highlights_for_file(
        &mut self,
        db: &RoverDb,
        file: &RsFile,
        annotation_result: &RsExternalLinterResult,
        min_applicability: Applicability,
    ) {
        let origin = file.containing_cargo_package(db).map(|it| it.origin());
        if origin != Some(PackageOrigin::Workspace) {
            return;
        }
        let Some(line_index) = file.file_id().and_then(|it| db.line_index(it)) else {
            tracing::error!(
                "Can't find document for {:?} in external linter",
                file.path(db)
            );
            return;
        };
        let root = file.syntax_node(db).syntax().clone();

        let mut filtered_messages: Vec<RsExternalLinterFilteredMessage> = Vec::new();
        for top_message in &annotation_result.messages {
            let Some(message) = RsExternalLinterFilteredMessage::filter_message(
                db,
                file,
                &line_index,
                &top_message.message,
            ) else {
                continue;
            };
            // Cargo can duplicate some error messages when `--all-targets` attribute is used
            if !filtered_messages.contains(&message) {
                filtered_messages.push(message);
            }
        }

        for message in filtered_messages {
            // We can't control what messages cargo generates, so we can't test them well.
            // Let's use the special message for tests to distinguish annotation from external
            // linter
            let description = if is_unit_test_mode() {
                RsExternalLinterUtils::TEST_MESSAGE.to_owned()
            } else {
                message.message
            };
            let mut annotation =
                Annotation::new(message.text_range, message.severity, Some(description));
            annotation.tooltip = Some(message.html_tooltip);
            annotation.highlight_kind = Some(convert_severity(message.severity));
            annotation.needs_update_on_typing = true;

            let mut applicable = message.quick_fixes.into_iter().filter(|fix| {
                applicability_rank(fix.applicability) <= applicability_rank(min_applicability)
            });
            if let (Some(fix), None) = (applicable.next(), applicable.next()) {
                let element = find_element_at(&root, fix.text_range.start())
                    .or_else(|| find_element_at(&root, fix.text_range.end() - TextSize::new(1)));
                let suppress_fixes = match (element, &message.lint) {
                    (Some(element), Some(lint)) => {
                        let element = token_element(&element);
                        RsSuppressQuickFix::create_suppress_fixes(db, &element, lint)
                    }
                    _ => Vec::new(),
                };
                annotation.fixes.push(Box::new(fix));
                annotation.fixes.extend(
                    suppress_fixes
                        .into_iter()
                        .map(|it| Box::new(it) as Box<dyn LocalQuickFix>),
                );
            }
            self.push(annotation);
        }
    }
}

/// The node containing `token`, the element suppress fixes are created for.
fn token_element(token: &SyntaxToken) -> PsiNode<RsNode> {
    PsiNode::new(RsNode::from(
        token.parent().expect("a token always has a parent"),
    ))
}

/// The position of `applicability` in the order of the Rustc `Applicability` declaration.
fn applicability_rank(applicability: Applicability) -> u8 {
    match applicability {
        Applicability::MachineApplicable => 0,
        Applicability::MaybeIncorrect => 1,
        Applicability::HasPlaceholders => 2,
        Applicability::Unspecified => 3,
    }
}

fn convert_severity(severity: HighlightSeverity) -> ProblemHighlightType {
    match severity {
        HighlightSeverity::Error => ProblemHighlightType::Error,
        HighlightSeverity::Warning => ProblemHighlightType::Warning,
        HighlightSeverity::WeakWarning => ProblemHighlightType::WeakWarning,
        HighlightSeverity::Information | HighlightSeverity::TextAttributes => {
            ProblemHighlightType::Information
        }
    }
}

const RUST_EXTERNAL_LINTER_ID: &str = "RsExternalLinterOptions";

/// The compiler messages of an external linter run, with the duration of the run in
/// milliseconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsExternalLinterResult {
    pub messages: Vec<CargoTopMessage>,
    pub execution_time: u64,
}

impl RsExternalLinterResult {
    pub fn new(command_output: &[String], execution_time: u64) -> RsExternalLinterResult {
        let messages = command_output
            .iter()
            .filter(|line| MESSAGE_REGEX.is_match(line))
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(Value::is_object)
            .filter_map(|json| CargoTopMessage::from_json(&json))
            .collect();
        RsExternalLinterResult {
            messages,
            execution_time,
        }
    }
}

static MESSAGE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^\s*\{.*"message".*$"#).expect("valid regex"));

/// A compiler message about the annotated file, ready to be shown.
#[derive(Debug, PartialEq)]
struct RsExternalLinterFilteredMessage {
    severity: HighlightSeverity,
    text_range: TextRange,
    message: String,
    html_tooltip: String,
    lint: Option<RsLint>,
    quick_fixes: Vec<ApplySuggestionFix>,
}

impl RsExternalLinterFilteredMessage {
    /// The message if it is about `file` and worth showing: global messages, the final
    /// "aborting due to" summaries and syntax errors are skipped.
    fn filter_message(
        db: &RoverDb,
        file: &RsFile,
        line_index: &LineIndex,
        message: &RustcMessage,
    ) -> Option<RsExternalLinterFilteredMessage> {
        if message.message.starts_with("aborting due to")
            || message.message.starts_with("cannot continue")
        {
            return None;
        }

        let severity = match message.level.as_str() {
            "error" => HighlightSeverity::Error,
            "warning" => HighlightSeverity::WeakWarning,
            _ => HighlightSeverity::Information,
        };

        // Some error messages are global, and we *could* show then atop of the editor,
        // but they look rather ugly, so just skip them.
        let span = message.main_span()?;

        const SYNTAX_ERRORS: [&str; 2] = ["expected pattern", "unexpected token"];
        let label = span.label.as_deref().unwrap_or("");
        if SYNTAX_ERRORS
            .iter()
            .any(|it| label.contains(it) || message.message.contains(it))
        {
            return None;
        }

        let span_file_path = span.file_name.replace('\\', "/");
        if !file.path(db)?.as_str().ends_with(&span_file_path) {
            return None;
        }

        let text_range = span.to_text_range(line_index)?;

        let mut tooltip = escape_urls(&format_message(&escape_html4(&message.message)));
        if let Some(code) = format_as_link(message.code.as_ref().map(|it| it.code.as_str())) {
            tooltip.push_str(&format!(" [{code}]"));
        }

        let mut details = Vec::new();
        if let Some(label) = &span.label
            && !message.message.starts_with(label.as_str())
        {
            details.push(escape_html4(label));
        }
        details.extend(
            message
                .children
                .iter()
                .filter(|it| !it.message.trim().is_empty())
                .map(|it| format!("{}: {}", it.level.capitalized(), escape_html4(&it.message))),
        );
        let details: Vec<String> = details.iter().map(|it| format_message(it)).collect();
        tooltip.push_str(&escape_urls(&format!("<br>{}", details.join("<br>"))));

        Some(RsExternalLinterFilteredMessage {
            severity,
            text_range,
            message: message.message.capitalized(),
            html_tooltip: tooltip,
            lint: message
                .code
                .as_ref()
                .map(|it| RsLint::ExternalLinterLint(it.code.as_str().into())),
            quick_fixes: collect_quick_fixes(db, file, message),
        })
    }
}

fn escape_urls(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut last_end = 0;
    let mut search_from = 0;
    while let Some(url) = URL_REGEX.find_at(text, search_from) {
        let preceding = text[..url.start()].chars().next_back();
        if url.as_str().starts_with("www.")
            && preceding.is_some_and(|it| it.is_alphanumeric() || it == '_' || it == '.')
        {
            search_from =
                url.start() + text[url.start()..].chars().next().map_or(1, char::len_utf8);
            continue;
        }
        result.push_str(&text[last_end..url.start()]);
        result.push_str(&format!("<a href='{0}'>{0}</a>", url.as_str()));
        last_end = url.end();
        search_from = url.end();
    }
    result.push_str(&text[last_end..]);
    result
}

fn format_as_link(code: Option<&str>) -> Option<String> {
    let code = code.filter(|it| ERROR_REGEX.is_match(it))?;
    Some(format!("<a href=\"{ERROR_INDEX_URL}#{code}\">{code}</a>"))
}

fn collect_quick_fixes(
    db: &RoverDb,
    file: &RsFile,
    message: &RustcMessage,
) -> Vec<ApplySuggestionFix> {
    let root = file.syntax_node(db).syntax().clone();
    let line_index = file.file_id().and_then(|it| db.line_index(it));
    let mut quick_fixes = Vec::new();
    if let Some(line_index) = line_index {
        collect_quick_fixes_to(&root, &line_index, message, &mut quick_fixes);
    }
    quick_fixes
}

fn collect_quick_fixes_to(
    root: &rover_syntax::red::SyntaxNode,
    line_index: &LineIndex,
    message: &RustcMessage,
    quick_fixes: &mut Vec<ApplySuggestionFix>,
) {
    let mut primary = message
        .spans
        .iter()
        .filter(|it| it.is_primary && it.is_valid());
    let span = match (primary.next(), primary.next()) {
        (Some(span), None) => Some(span),
        _ => None,
    };
    quick_fixes.extend(create_quick_fix(root, line_index, span, &message.message));
    for child in &message.children {
        collect_quick_fixes_to(root, line_index, child, quick_fixes);
    }
}

fn create_quick_fix(
    root: &rover_syntax::red::SyntaxNode,
    line_index: &LineIndex,
    span: Option<&RustcSpan>,
    message: &str,
) -> Option<ApplySuggestionFix> {
    let span = span?;
    let replacement = span.suggested_replacement.as_ref()?;
    let applicability = span.suggestion_applicability?;
    let text_range = span.to_text_range(line_index)?;
    let end_element = find_element_at(root, text_range.end() - TextSize::new(1))?;
    let start_element =
        find_element_at(root, text_range.start()).unwrap_or_else(|| end_element.clone());
    Some(ApplySuggestionFix::new(
        message.to_owned(),
        replacement.clone(),
        applicability,
        start_element,
        end_element,
        text_range,
    ))
}

/// Groups consecutive lines of `message` into paragraphs and lists (lines starting with `-`).
fn format_message(message: &str) -> String {
    struct Group {
        is_list: bool,
        lines: Vec<String>,
    }

    let mut groups: Vec<Group> = Vec::new();
    for line_with_prefix in message.split('\n') {
        let (is_list_item, line) = if line_with_prefix.starts_with('-') {
            (true, line_with_prefix.chars().skip(2).collect())
        } else {
            (false, line_with_prefix.to_owned())
        };
        match groups.last_mut() {
            Some(group) if group.is_list == is_list_item => group.lines.push(line),
            _ => groups.push(Group {
                is_list: is_list_item,
                lines: vec![line],
            }),
        }
    }

    groups
        .iter()
        .map(|group| {
            if group.is_list {
                format!("<ul><li>{}</ul>", group.lines.join("<li>"))
            } else {
                group.lines.join("<br>")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Apache Commons Lang's `StringEscapeUtils.escapeHtml4`.
fn escape_html4(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => result.push_str("&quot;"),
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            _ => match html4_entity(c as u32) {
                Some(name) => {
                    result.push('&');
                    result.push_str(name);
                    result.push(';');
                }
                None => result.push(c),
            },
        }
    }
    result
}

fn html4_entity(code: u32) -> Option<&'static str> {
    const LATIN1: [&str; 96] = [
        "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf",
        "laquo", "not", "shy", "reg", "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro",
        "para", "middot", "cedil", "sup1", "ordm", "raquo", "frac14", "frac12", "frac34", "iquest",
        "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig", "Ccedil", "Egrave",
        "Eacute", "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve",
        "Oacute", "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc",
        "Uuml", "Yacute", "THORN", "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring",
        "aelig", "ccedil", "egrave", "eacute", "ecirc", "euml", "igrave", "iacute", "icirc",
        "iuml", "eth", "ntilde", "ograve", "oacute", "ocirc", "otilde", "ouml", "divide", "oslash",
        "ugrave", "uacute", "ucirc", "uuml", "yacute", "thorn", "yuml",
    ];
    const GREEK_UPPER: [&str; 25] = [
        "Alpha", "Beta", "Gamma", "Delta", "Epsilon", "Zeta", "Eta", "Theta", "Iota", "Kappa",
        "Lambda", "Mu", "Nu", "Xi", "Omicron", "Pi", "Rho", "", "Sigma", "Tau", "Upsilon", "Phi",
        "Chi", "Psi", "Omega",
    ];
    const GREEK_LOWER: [&str; 25] = [
        "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
        "lambda", "mu", "nu", "xi", "omicron", "pi", "rho", "sigmaf", "sigma", "tau", "upsilon",
        "phi", "chi", "psi", "omega",
    ];
    const OTHERS: [(u32, &str); 103] = [
        (338, "OElig"),
        (339, "oelig"),
        (352, "Scaron"),
        (353, "scaron"),
        (376, "Yuml"),
        (402, "fnof"),
        (710, "circ"),
        (732, "tilde"),
        (977, "thetasym"),
        (978, "upsih"),
        (982, "piv"),
        (8194, "ensp"),
        (8195, "emsp"),
        (8201, "thinsp"),
        (8204, "zwnj"),
        (8205, "zwj"),
        (8206, "lrm"),
        (8207, "rlm"),
        (8211, "ndash"),
        (8212, "mdash"),
        (8216, "lsquo"),
        (8217, "rsquo"),
        (8218, "sbquo"),
        (8220, "ldquo"),
        (8221, "rdquo"),
        (8222, "bdquo"),
        (8224, "dagger"),
        (8225, "Dagger"),
        (8226, "bull"),
        (8230, "hellip"),
        (8240, "permil"),
        (8242, "prime"),
        (8243, "Prime"),
        (8249, "lsaquo"),
        (8250, "rsaquo"),
        (8254, "oline"),
        (8260, "frasl"),
        (8364, "euro"),
        (8465, "image"),
        (8472, "weierp"),
        (8476, "real"),
        (8482, "trade"),
        (8501, "alefsym"),
        (8592, "larr"),
        (8593, "uarr"),
        (8594, "rarr"),
        (8595, "darr"),
        (8596, "harr"),
        (8629, "crarr"),
        (8656, "lArr"),
        (8657, "uArr"),
        (8658, "rArr"),
        (8659, "dArr"),
        (8660, "hArr"),
        (8704, "forall"),
        (8706, "part"),
        (8707, "exist"),
        (8709, "empty"),
        (8711, "nabla"),
        (8712, "isin"),
        (8713, "notin"),
        (8715, "ni"),
        (8719, "prod"),
        (8721, "sum"),
        (8722, "minus"),
        (8727, "lowast"),
        (8730, "radic"),
        (8733, "prop"),
        (8734, "infin"),
        (8736, "ang"),
        (8743, "and"),
        (8744, "or"),
        (8745, "cap"),
        (8746, "cup"),
        (8747, "int"),
        (8756, "there4"),
        (8764, "sim"),
        (8773, "cong"),
        (8776, "asymp"),
        (8800, "ne"),
        (8801, "equiv"),
        (8804, "le"),
        (8805, "ge"),
        (8834, "sub"),
        (8835, "sup"),
        (8836, "nsub"),
        (8838, "sube"),
        (8839, "supe"),
        (8853, "oplus"),
        (8855, "otimes"),
        (8869, "perp"),
        (8901, "sdot"),
        (8968, "lceil"),
        (8969, "rceil"),
        (8970, "lfloor"),
        (8971, "rfloor"),
        (9001, "lang"),
        (9002, "rang"),
        (9674, "loz"),
        (9824, "spades"),
        (9827, "clubs"),
        (9829, "hearts"),
        (9830, "diams"),
    ];
    let index = |base: u32| usize::try_from(code - base).ok();
    match code {
        160..=255 => index(160).map(|it| LATIN1[it]),
        913..=937 => Some(GREEK_UPPER[index(913)?]).filter(|it| !it.is_empty()),
        945..=969 => index(945).map(|it| GREEK_LOWER[it]),
        _ => OTHERS
            .iter()
            .find_map(|&(entity, name)| (entity == code).then_some(name)),
    }
}

static ERROR_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^E\d{4}$").expect("valid regex"));

/// IntelliJ's `URLUtil.URL_PATTERN` without its look-behind, which excludes `www.` preceded by
/// a letter, a digit, `_` or `.`; check that condition at the match start.
static URL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(mailto:|(news|(ht|f)tp(s?))://|(www\.))[-A-Za-z0-9+$&@#/%?=~_|!:,.;]*[-A-Za-z0-9+$&@#/%=~_|]",
    )
    .expect("valid regex")
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_message_groups_lines() {
        assert_eq!(format_message("a\nb"), "a<br>b");
        assert_eq!(
            format_message("a\n- b\n- c\nd"),
            "a, <ul><li>b<li>c</ul>, d"
        );
    }

    #[test]
    fn escape_html4_escapes_entities() {
        assert_eq!(
            escape_html4("a<b> & \"c\" 'd' \u{a0}\u{3b1}\u{2019}"),
            "a&lt;b&gt; &amp; &quot;c&quot; 'd' &nbsp;&alpha;&rsquo;"
        );
        assert_eq!(escape_html4("\u{3a2}\u{3a9}"), "\u{3a2}&Omega;");
    }

    #[test]
    fn escape_urls_wraps_links() {
        assert_eq!(
            escape_urls("see https://example.com/a?b=1."),
            "see <a href='https://example.com/a?b=1'>https://example.com/a?b=1</a>."
        );
        assert_eq!(escape_urls("x.www.foo.com"), "x.www.foo.com");
        assert_eq!(
            escape_urls("at www.foo.com"),
            "at <a href='www.foo.com'>www.foo.com</a>"
        );
    }

    #[test]
    fn message_regex_and_result() {
        let result =
            RsExternalLinterResult::new(&["not json".to_owned(), "{\"x\": 1}".to_owned()], 5);
        assert!(result.messages.is_empty());
        assert_eq!(result.execution_time, 5);
    }
}
