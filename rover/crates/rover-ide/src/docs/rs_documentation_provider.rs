//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/docs/RsDocumentationProvider.kt

use std::cell::RefCell;
use std::sync::LazyLock;

use parking_lot::RwLock;
use rover_base::openapiext::Testmark;
use rover_core::doc::RsDocPipelineRsDocCommentExt;
use rover_core::doc::RsDocRenderMode;
use rover_core::doc::psi::RsDocComment;
use rover_core::psi::element::{AnyRsItemElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsDocAndAttributeOwner, PsiElementSyntaxElementExt, RsDocAndAttributeOwner,
};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsConstParameter, RsImplItem, RsPatBinding, RsPath, RsTraitItem, RsTypeParameter,
    RsTypeReference, RsWherePred,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

const PSI_ELEMENT_PROTOCOL: &str = "psi_element://";

const DEFINITION_START: &str = "<div class='definition'><pre>";
const DEFINITION_END: &str = "</pre></div>";
const CONTENT_START: &str = "<div class='content'>";
const CONTENT_END: &str = "</div>";

/// Quick documentation, quick navigation info and external documentation links of Rust
/// elements.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDocumentationProvider;

impl RsDocumentationProvider {
    pub const STD_DOC_HOST: &'static str = "https://doc.rust-lang.org";

    /// The HTML quick documentation of `element`, `None` if there is nothing to show.
    pub fn generate_doc(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        original_element: Option<&SyntaxElement>,
    ) -> Option<String> {
        todo!()
    }

    /// The short HTML description of `element` shown on hover with a modifier pressed.
    pub fn get_quick_navigate_info(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        original_element: Option<&SyntaxElement>,
    ) -> Option<String> {
        todo!()
    }

    /// Passes every doc comment of `file` to `sink`, for rendered documentation view.
    pub fn collect_doc_comments(
        &self,
        db: &RoverDb,
        file: &RsFile,
        sink: impl FnMut(PsiNode<RsDocComment>),
    ) {
        todo!()
    }

    fn generate_doc_rs_doc_and_attribute_owner(
        &self,
        db: &RoverDb,
        element: &AnyRsDocAndAttributeOwner,
        buffer: &mut String,
    ) {
        todo!()
    }

    fn generate_doc_rs_pat_binding(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsPatBinding>,
        buffer: &mut String,
    ) {
        todo!()
    }

    fn generate_doc_rs_type_parameter(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsTypeParameter>,
        buffer: &mut String,
    ) {
        todo!()
    }

    fn generate_doc_rs_const_parameter(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsConstParameter>,
        buffer: &mut String,
    ) {
        todo!()
    }

    /// The documentation of a primitive type, taken from `primitive_docs.rs` of `std`.
    fn generate_doc_rs_path(&self, db: &RoverDb, element: &PsiNode<RsPath>, buffer: &mut String) {
        todo!()
    }

    /// The documentation of a keyword, taken from `keyword_docs.rs` of `std`.
    fn generate_custom_doc(&self, db: &RoverDb, element: &SyntaxElement, buffer: &mut String) {
        todo!()
    }

    /// The element a documentation link refers to: either an `RsQualifiedName` link or a path
    /// resolved in the context of `context`.
    pub fn get_documentation_element_for_link(
        &self,
        db: &RoverDb,
        link: &str,
        context: &SyntaxElement,
    ) -> Option<SyntaxElement> {
        todo!()
    }

    /// The URLs of the external documentation of `element` at `doc.rust-lang.org` or the
    /// configured documentation host of dependencies.
    pub fn get_url_for(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        original_element: Option<&SyntaxElement>,
    ) -> Vec<String> {
        todo!()
    }

    /// Shows the documentation of keywords like `self` or `super` themselves unless they are part
    /// of a path: then the documentation of the item the path refers to is wanted.
    pub fn get_custom_documentation_element(
        &self,
        db: &RoverDb,
        context_element: &SyntaxToken,
    ) -> Option<SyntaxElement> {
        let is_in_path = context_element
            .parent()
            .is_some_and(|parent| RsPath::can_cast(parent.kind()));
        let context_element = SyntaxElement::Token(context_element.clone());
        (context_element.is_keyword_like(db) && !is_in_path).then_some(context_element)
    }

    pub fn generate_rendered_doc(
        &self,
        db: &RoverDb,
        comment: &PsiNode<RsDocComment>,
    ) -> Option<String> {
        comment.documentation_as_html(db, RsDocRenderMode::InlineDocComment)
    }

    /// Whether `element` is documented at its external documentation host: it is neither
    /// `#[doc(hidden)]` nor private, and it is reachable through public modules.
    fn has_external_documentation(
        &self,
        db: &RoverDb,
        element: &AnyRsDocAndAttributeOwner,
    ) -> bool {
        todo!()
    }

    /// The file `name` next to the crate root of `std`.
    fn find_file_in_std_crate(&self, db: &RoverDb, name: &str) -> Option<RsFile> {
        todo!()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RsDocumentationProviderTestmarks;

impl RsDocumentationProviderTestmarks {
    pub const DOC_HIDDEN: Testmark = Testmark::new("DocHidden");
    pub const NOT_EXPORTED_MACRO: Testmark = Testmark::new("NotExportedMacro");
    pub const PKG_WITHOUT_SOURCE: Testmark = Testmark::new("PkgWithoutSource");
    pub const NON_DEPENDENCY: Testmark = Testmark::new("NonDependency");
}

pub const EXTERNAL_DOCUMENTATION_URL_SETTING_KEY: &str = "org.rust.external.doc.url";

const DEFAULT_EXTERNAL_DOCUMENTATION_URL: &str = "https://docs.rs/";

static EXTERNAL_DOCUMENTATION_URL: LazyLock<RwLock<String>> =
    LazyLock::new(|| RwLock::new(DEFAULT_EXTERNAL_DOCUMENTATION_URL.to_owned()));

thread_local! {
    static EXTERNAL_DOCUMENTATION_URL_OVERRIDE: RefCell<Option<String>> =
        const { RefCell::new(None) };
}

/// Sets the advanced setting [`EXTERNAL_DOCUMENTATION_URL_SETTING_KEY`].
pub fn set_external_documentation_url(url: String) {
    *EXTERNAL_DOCUMENTATION_URL.write() = url;
}

/// Returns the base URL used for creating external code and crate documentation links.
pub fn get_external_documentation_base_url() -> String {
    let url = EXTERNAL_DOCUMENTATION_URL_OVERRIDE
        .with_borrow(Clone::clone)
        .unwrap_or_else(|| EXTERNAL_DOCUMENTATION_URL.read().clone());
    if url.ends_with('/') {
        url
    } else {
        format!("{url}/")
    }
}

/// Runs `action` with `url` as the external documentation base URL of the current thread, so
/// that tests running in parallel do not observe each other's URLs.
pub fn with_external_documentation_base_url(url: &str, action: impl FnOnce()) {
    struct Restore(Option<String>);

    impl Drop for Restore {
        fn drop(&mut self) {
            let original = self.0.take();
            EXTERNAL_DOCUMENTATION_URL_OVERRIDE.set(original);
        }
    }

    let _restore = Restore(EXTERNAL_DOCUMENTATION_URL_OVERRIDE.replace(Some(url.to_owned())));
    action();
}

pub trait RsDocumentationProviderExt {
    /// Appends the HTML signature of the declaration, e.g. `pub fn <b>foo</b>(x: i32)`, with
    /// the lines of its where clause separated by `<br>`.
    fn signature(&self, db: &RoverDb, builder: &mut String);
}

impl<T: RsDocAndAttributeOwner + ?Sized> RsDocumentationProviderExt for T {
    fn signature(&self, db: &RoverDb, builder: &mut String) {
        todo!()
    }
}

/// Appends the lines locating the element: its module, or its impl or trait for members.
fn header(db: &RoverDb, owner: &AnyRsDocAndAttributeOwner, buffer: &mut String) {
    todo!()
}

fn declaration_text_rs_impl_item(db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> Vec<String> {
    todo!()
}

fn declaration_text_rs_trait_item(db: &RoverDb, trait_: &PsiNode<RsTraitItem>) -> Vec<String> {
    todo!()
}

fn declaration_modifiers(db: &RoverDb, item: &AnyRsItemElement) -> Vec<String> {
    todo!()
}

/// The lines of a where clause: `where` followed by one indented line per predicate.
fn documentation_text(db: &RoverDb, where_preds: &[PsiNode<RsWherePred>]) -> Vec<String> {
    todo!()
}

fn presentable_qualified_mod_name(
    db: &RoverDb,
    owner: &AnyRsDocAndAttributeOwner,
) -> Option<String> {
    todo!()
}

fn generate_documentation(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    buffer: &mut String,
    prefix: &str,
    suffix: &str,
) {
    todo!()
}

fn generate_path_documentation(db: &RoverDb, element: &PsiNode<RsPath>, buffer: &mut String) {
    todo!()
}

fn generate_type_reference_documentation(
    db: &RoverDb,
    element: &PsiNode<RsTypeReference>,
    buffer: &mut String,
) {
    todo!()
}

/// Whether the path should be rendered as a link: it resolves to something other than a type
/// parameter.
fn is_link_needed(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    todo!()
}

fn link(db: &RoverDb, path: &PsiNode<RsPath>) -> String {
    todo!()
}

fn create_link(buffer: &mut String, ref_text: &str, text: &str) {
    buffer.push_str("<a href=\"");
    buffer.push_str(PSI_ELEMENT_PROTOCOL);
    buffer.push_str(ref_text);
    buffer.push_str("\">");
    buffer.push_str(text);
    buffer.push_str("</a>");
}

fn definition(buffer: &mut String, block: impl FnOnce(&mut String)) {
    buffer.push_str(DEFINITION_START);
    block(buffer);
    buffer.push_str(DEFINITION_END);
}

fn content(buffer: &mut String, block: impl FnOnce(&mut String)) {
    buffer.push_str(CONTENT_START);
    block(buffer);
    buffer.push_str(CONTENT_END);
}

fn b(buffer: &mut String, action: impl FnOnce(&mut String)) {
    buffer.push_str("<b>");
    action(buffer);
    buffer.push_str("</b>");
}
