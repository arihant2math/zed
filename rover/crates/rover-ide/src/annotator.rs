pub mod annotation_session_ex;
pub use self::annotation_session_ex::*;
pub mod annotator_base;
pub use self::annotator_base::*;
pub mod format;
pub mod rs_annotation_holder;
pub use self::rs_annotation_holder::*;
pub mod rs_attr_error_annotator;
pub use self::rs_attr_error_annotator::*;
pub mod rs_attr_highlighting_annotator;
pub use self::rs_attr_highlighting_annotator::*;
pub mod rs_cfg_disabled_code_annotator;
pub use self::rs_cfg_disabled_code_annotator::*;
pub mod rs_doc_highlighting_annotator;
pub use self::rs_doc_highlighting_annotator::*;
pub mod rs_doctest_annotator;
pub use self::rs_doctest_annotator::*;
pub mod rs_edition2018_keywords_annotator;
pub use self::rs_edition2018_keywords_annotator::*;
pub mod rs_error_annotator;
pub use self::rs_error_annotator::*;
pub mod rs_expression_annotator;
pub use self::rs_expression_annotator::*;
pub mod rs_external_linter_fixes;
pub use self::rs_external_linter_fixes::*;
pub mod rs_external_linter_pass;
pub use self::rs_external_linter_pass::*;
pub mod rs_external_linter_utils;
pub use self::rs_external_linter_utils::*;
pub mod rs_highlighting_annotator;
pub use self::rs_highlighting_annotator::*;
pub mod rs_highlighting_mutable_annotator;
pub use self::rs_highlighting_mutable_annotator::*;
pub mod rs_highlighting_pass_factory_registrar;
pub use self::rs_highlighting_pass_factory_registrar::*;
pub mod rs_literal_annotator;
pub use self::rs_literal_annotator::*;
pub mod rs_macro_expansion_highlighting_pass;
pub use self::rs_macro_expansion_highlighting_pass::*;
pub mod rs_syntax_errors_annotator;
pub use self::rs_syntax_errors_annotator::*;
pub mod rs_unsafe_expression_annotator;
pub use self::rs_unsafe_expression_annotator::*;

use self::format::RsFormatMacroAnnotator;
use crate::framework::annotator::Annotator;

/// The annotators of Rust files with their class names, in the registration order of
/// `rust-core.xml`.
pub static ALL_ANNOTATORS: &[(&str, &dyn Annotator)] = &[
    (RsDoctestAnnotator::NAME, &RsDoctestAnnotator),
    (RsAttrErrorAnnotator::NAME, &RsAttrErrorAnnotator),
    (RsDocHighlightingAnnotator::NAME, &RsDocHighlightingAnnotator),
    (RsSyntaxErrorsAnnotator::NAME, &RsSyntaxErrorsAnnotator),
    (RsEdition2018KeywordsAnnotator::NAME, &RsEdition2018KeywordsAnnotator),
    (RsLiteralAnnotator::NAME, &RsLiteralAnnotator),
    (RsFormatMacroAnnotator::NAME, &RsFormatMacroAnnotator),
    (RsAttrHighlightingAnnotator::NAME, &RsAttrHighlightingAnnotator),
    (RsHighlightingAnnotator::NAME, &RsHighlightingAnnotator),
    (RsHighlightingMutableAnnotator::NAME, &RsHighlightingMutableAnnotator),
    (RsExpressionAnnotator::NAME, &RsExpressionAnnotator),
    (RsErrorAnnotator::NAME, &RsErrorAnnotator),
    (RsUnsafeExpressionAnnotator::NAME, &RsUnsafeExpressionAnnotator),
    (RsCfgDisabledCodeAnnotator::NAME, &RsCfgDisabledCodeAnnotator),
];
