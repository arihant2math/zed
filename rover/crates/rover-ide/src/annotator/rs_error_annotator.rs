//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsErrorAnnotator.kt

use std::sync::Arc;

use parking_lot::Mutex;
use rover_base::ids::FileId;
use rover_base::user_data::Key;
use rover_cargo::project::workspace::Edition;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::resolve::Namespace;
use rover_core::utils::rs_diagnostic::FunctionType;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsCallExpr, RsFunction, RsMethodCall, RsValueArgumentList};
use rover_syntax::names_validator::RsNamesValidator;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::SyntaxElement;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::framework::annotator::AnnotationHolder;

/// Reports the semantic errors of the `E0xxx` family and unstable features used without being
/// enabled: unresolved or private references, duplicate definitions, invalid labels and
/// lifetimes, wrong argument counts, misplaced items, invalid trait implementations and so on.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsErrorAnnotator;

impl RsErrorAnnotator {
    /// Whether highlighting an element also re-highlights its parents, IntelliJ's
    /// `HighlightRangeExtension.isForceHighlightParents`: true for Rust files.
    pub fn is_force_highlight_parents(&self, db: &RoverDb, file_id: FileId) -> bool {
        todo!()
    }
}

impl AnnotatorBase for RsErrorAnnotator {
    const NAME: &'static str = "RsErrorAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        todo!()
    }
}

/// What the arity check of a call needs to know about the callee.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FunctionCallContext {
    pub expected_parameter_count: usize,
    pub function_type: FunctionType,
    pub function: Option<PsiNode<RsFunction>>,
}

pub trait RsErrorAnnotatorRsValueArgumentListExt {
    /// The context of the call or method call the arguments belong to.
    fn get_function_call_context(&self, db: &RoverDb) -> Option<FunctionCallContext>;
}

impl RsErrorAnnotatorRsValueArgumentListExt for PsiNode<RsValueArgumentList> {
    fn get_function_call_context(&self, db: &RoverDb) -> Option<FunctionCallContext> {
        todo!()
    }
}

pub trait RsErrorAnnotatorRsCallExprExt {
    /// The context of a call of a function, closure or function pointer, by the adjusted type of
    /// the callee.
    fn get_function_call_context(&self, db: &RoverDb) -> Option<FunctionCallContext>;
}

impl RsErrorAnnotatorRsCallExprExt for PsiNode<RsCallExpr> {
    fn get_function_call_context(&self, db: &RoverDb) -> Option<FunctionCallContext> {
        todo!()
    }
}

pub trait RsErrorAnnotatorRsMethodCallExt {
    /// The context of a call of the method the call resolves to.
    fn get_function_call_context(&self, db: &RoverDb) -> Option<FunctionCallContext>;
}

impl RsErrorAnnotatorRsMethodCallExt for PsiNode<RsMethodCall> {
    fn get_function_call_context(&self, db: &RoverDb) -> Option<FunctionCallContext> {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DuplicateInfo {
    namespace: Namespace,
    name: SmolStr,
    /// All elements in scope with this `name` and `namespace`.
    elements: Vec<AnyRsElement>,
}

type DuplicatesMap = FxHashMap<AnyRsElement, DuplicateInfo>;

/// The duplicates of the scopes of the file, by scope.
static DUPLICATES_BY_SCOPE: Key<Mutex<FxHashMap<NodeKey, Arc<DuplicatesMap>>>> =
    Key::new("org.rust.ide.annotator.RsErrorAnnotator.duplicates");

fn is_illegal_lifetime_name(name: Option<&str>, edition: Option<Edition>) -> bool {
    let Some(name) = name else {
        return false;
    };
    if RsNamesValidator::RESERVED_LIFETIME_NAMES.contains(&name) {
        return false;
    }
    let mut chars = name.chars();
    chars.next();
    keywords(edition).contains(&chars.as_str())
}

fn is_invalid_label_name(name: &str, edition: Option<Edition>) -> bool {
    keywords(edition).contains(&name.strip_prefix('\'').unwrap_or(name))
}

fn keywords(edition: Option<Edition>) -> &'static [&'static str] {
    match edition {
        Some(edition) if edition <= Edition::Edition2015 => KEYWORDS_EDITION_2015,
        _ => KEYWORDS_EDITION_2018,
    }
}

const KEYWORDS_EDITION_2015: &[&str] = &[
    "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof", "unsized",
    "virtual", "yield", "as", "break", "const", "continue", "crate", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];

const KEYWORDS_EDITION_2018: &[&str] = &[
    "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof", "unsized",
    "virtual", "yield", "as", "break", "const", "continue", "crate", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "async", "await", "dyn", "try",
];
