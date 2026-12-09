//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsLitExprReferenceContributor.kt

use std::sync::{Arc, LazyLock};

use regex::Regex;
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsFunction, RsLitExpr, RsTraitItem, RsValueArgumentList, RsValueParameter,
};
use rover_syntax::literal::RsLiteralKind;
use smol_str::SmolStr;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::resolve::{ImplLookup, KnownItems};
use crate::types::bound_element::BoundElement;

/// Contributes references to string literals: file references of paths (in `include!`-like
/// macros, `#[path]` attributes and arguments of `AsRef<Path>` parameters) and web
/// references of URLs.
#[derive(Debug, Clone, Copy)]
pub struct RsLitExprReferenceContributor;

impl RsLitExprReferenceContributor {
    /// The references of `element` from all reference providers: file references of path
    /// literals, GitHub issue references, and, with a lower priority (so that other references
    /// can override them), general URL references.
    pub fn get_references(db: &RoverDb, element: &PsiNode<RsLitExpr>) -> Vec<RsLitExprReference> {
        todo!()
    }
}

/// A reference contributed to a string literal by [`RsLitExprReferenceContributor`].
#[derive(Debug, Clone)]
pub enum RsLitExprReference {
    File(FileReference),
    Web(WebReference),
}

/// A reference of a part of a string literal to a URL, IntelliJ's `WebReference`. It doesn't
/// point to any element.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WebReference {
    pub element: PsiNode<RsLitExpr>,
    pub range_in_element: TextRange,
    pub url: String,
}

impl WebReference {
    pub fn new(
        element: PsiNode<RsLitExpr>,
        range_in_element: TextRange,
        url: String,
    ) -> WebReference {
        WebReference {
            element,
            range_in_element,
            url,
        }
    }
}

/// A reference of a segment of a file path in a string literal to a file or a directory,
/// IntelliJ's `FileReference`.
#[derive(Debug, Clone)]
pub struct FileReference {
    set: Arc<RsLiteralFileReferenceSet>,
    /// The position of the segment in the path.
    pub index: usize,
    pub range_in_element: TextRange,
    pub text: SmolStr,
}

impl FileReference {
    pub fn element(&self) -> &PsiNode<RsLitExpr> {
        &self.set.element
    }

    pub fn file_reference_set(&self) -> &Arc<RsLiteralFileReferenceSet> {
        &self.set
    }

    /// The files and directories the segment resolves to, relative to the resolve results of
    /// the previous segment or to the default contexts of the set for the first segment.
    pub fn multi_resolve(&self, db: &RoverDb) -> Vec<VfsPath> {
        todo!()
    }

    pub fn resolve(&self, db: &RoverDb) -> Option<VfsPath> {
        let mut resolved = self.multi_resolve(db);
        if resolved.len() == 1 {
            resolved.pop()
        } else {
            None
        }
    }

    /// The completion variants of the segment: the children of its contexts accepted by
    /// [`RsLiteralFileReferenceSet::reference_completion_filter`].
    pub fn variants(&self, db: &RoverDb) -> Vec<VfsPath> {
        todo!()
    }
}

/// The file references of the segments of a path in a string literal, IntelliJ's
/// `FileReferenceSet`.
#[derive(Debug, Clone)]
pub struct RsLiteralFileReferenceSet {
    path_string: String,
    element: PsiNode<RsLitExpr>,
    start_offset: TextSize,
    is_case_sensitive: bool,
}

impl RsLiteralFileReferenceSet {
    pub fn new(
        path_string: String,
        element: PsiNode<RsLitExpr>,
        start_offset: TextSize,
        is_case_sensitive: bool,
    ) -> Arc<RsLiteralFileReferenceSet> {
        Arc::new(RsLiteralFileReferenceSet {
            path_string,
            element,
            start_offset,
            is_case_sensitive,
        })
    }

    pub fn path_string(&self) -> &str {
        &self.path_string
    }

    pub fn element(&self) -> &PsiNode<RsLitExpr> {
        &self.element
    }

    pub fn start_offset(&self) -> TextSize {
        self.start_offset
    }

    pub fn is_case_sensitive(&self) -> bool {
        self.is_case_sensitive
    }

    pub fn all_references(self: &Arc<Self>, db: &RoverDb) -> Vec<FileReference> {
        todo!()
    }

    /// The directories the path is relative to: the directory owned by the module of a
    /// `#[path]` attribute, the directory of the file of an `include!`-like macro call, and
    /// the workspace root otherwise.
    pub fn default_contexts(&self, db: &RoverDb) -> Vec<VfsPath> {
        todo!()
    }

    /// Whether `item` is a completion variant: only directories and Rust files in `#[path]`
    /// attributes, any item otherwise.
    pub fn reference_completion_filter(&self, db: &RoverDb, item: &VfsPath) -> bool {
        todo!()
    }
}

struct RsFileReferenceProvider;

impl RsFileReferenceProvider {
    fn get_references_by_element(db: &RoverDb, element: &PsiNode<RsLitExpr>) -> Vec<FileReference> {
        todo!()
    }
}

/// `include!`-like macro literals, `#[path]` attribute literals and path value literals.
fn is_file_reference_literal(db: &RoverDb, expr: &PsiNode<RsLitExpr>) -> bool {
    todo!()
}

/// A string literal passed as a path: `Path::new("...")`, `PathBuf::from("...")` or an
/// argument of an `AsRef<Path>` parameter.
fn is_path_value_literal(db: &RoverDb, expr: &PsiNode<RsLitExpr>) -> bool {
    todo!()
}

fn is_path_lit_expr(db: &RoverDb, expr: &PsiNode<RsLitExpr>) -> bool {
    todo!()
}

/// `fn foo<P: AsRef<Path>>(p: P)`
fn is_as_ref_path_generic(
    db: &RoverDb,
    lookup: &ImplLookup,
    known_items: &KnownItems,
    parameter: &PsiNode<RsValueParameter>,
) -> bool {
    todo!()
}

/// `fn foo(p: impl AsRef<Path>)`
fn is_impl_as_ref_path(
    db: &RoverDb,
    known_items: &KnownItems,
    parameter: &PsiNode<RsValueParameter>,
) -> bool {
    todo!()
}

fn is_as_ref_path(
    db: &RoverDb,
    known_items: &KnownItems,
    trait_: &BoundElement<PsiNode<RsTraitItem>>,
) -> bool {
    todo!()
}

fn get_function_and_arguments(
    db: &RoverDb,
    expr: &PsiNode<RsLitExpr>,
) -> Option<(PsiNode<RsFunction>, PsiNode<RsValueArgumentList>)> {
    todo!()
}

trait RsLiteralWebReferenceProviderBase {
    /// Web references do not point to any real element.
    fn accepts_target(&self, _target: &AnyRsElement) -> bool {
        false
    }

    fn get_references_by_element(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsLitExpr>,
    ) -> Vec<WebReference> {
        todo!()
    }

    fn get_references_by_string_literal(
        &self,
        db: &RoverDb,
        expr: &PsiNode<RsLitExpr>,
        literal: &RsLiteralKind,
    ) -> Vec<WebReference>;
}

/// References of the whitespace separated words of a string literal that are URLs.
struct RsLiteralGeneralUrlProvider;

static SPACE_SPLITTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s").expect("invariant: valid regex"));

impl RsLiteralWebReferenceProviderBase for RsLiteralGeneralUrlProvider {
    fn get_references_by_string_literal(
        &self,
        db: &RoverDb,
        expr: &PsiNode<RsLitExpr>,
        literal: &RsLiteralKind,
    ) -> Vec<WebReference> {
        todo!()
    }
}

/// References of `issue` values of `#[unstable]` and `#[rustc_const_unstable]` attributes of
/// the standard library to their rust-lang/rust GitHub issues.
struct RsLiteralGitHubIssueProvider;

impl RsLiteralGitHubIssueProvider {
    const RUST_ISSUE_ATTR_NAMES: &[&str] = &["unstable", "rustc_const_unstable"];
}

impl RsLiteralWebReferenceProviderBase for RsLiteralGitHubIssueProvider {
    fn get_references_by_string_literal(
        &self,
        db: &RoverDb,
        expr: &PsiNode<RsLitExpr>,
        literal: &RsLiteralKind,
    ) -> Vec<WebReference> {
        todo!()
    }
}

/// IntelliJ's `GlobalPathReferenceProvider.isWebReferenceUrl`.
fn is_web_reference_url(url: &str) -> bool {
    ["http://", "https://", "about:", "jetbrains://", "mailto:"]
        .iter()
        .any(|prefix| url.starts_with(prefix))
}
