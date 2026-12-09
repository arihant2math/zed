//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsImplTraitMemberCompletionProvider.kt

use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::ext::AnyRsAbstractable;
use rover_core::types::RsPsiSubstitution;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsConstant, RsFunction, RsImplItem, RsTypeAlias};
use rover_syntax::pattern::{ProcessingContext, PsiPattern};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::RS_COMMENTS;

use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};
use crate::framework::editor::Editor;
use crate::refactoring::implement_members::MembersGenerator;

/// Completes the whole declarations of the not yet implemented members of the trait in trait
/// impls, possibly after an already typed `fn`, `const` or `type` keyword.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsImplTraitMemberCompletionProvider;

/// The keywords that start the declarations of the kinds of trait members.
const KEYWORD_TO_ABSTRACTABLE: &[(SyntaxKind, SyntaxKind)] = &[
    (SyntaxKind::FN, SyntaxKind::FUNCTION),
    (SyntaxKind::CONST, SyntaxKind::CONSTANT),
    (SyntaxKind::TYPE_KW, SyntaxKind::TYPE_ALIAS),
];

const KEYWORD_TOKEN_TYPES: TokenSet = TokenSet::new(&[
    SyntaxKind::FN.raw(),
    SyntaxKind::CONST.raw(),
    SyntaxKind::TYPE_KW.raw(),
    SyntaxKind::WHITE_SPACE.raw(),
    SyntaxKind::ERROR.raw(),
])
.union(RS_COMMENTS);

impl CompletionProvider for RsImplTraitMemberCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}

impl RsCompletionProvider for RsImplTraitMemberCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        RsPsiPattern::base_trait_or_impl_declaration().into()
    }
}

impl RsImplTraitMemberCompletionProvider {
    fn without_prefix_pattern() -> PsiPattern {
        RsPsiPattern::base_trait_or_impl_declaration().and(RsPsiPattern::on_statement_beginning())
    }

    /// The `fn`, `const` or `type` keyword typed before `element`.
    fn get_previous_keyword(element: &SyntaxToken) -> Option<SyntaxElement> {
        todo!()
    }
}

fn get_completion(
    db: &RoverDb,
    target: &AnyRsAbstractable,
    impl_: &PsiNode<RsImplItem>,
    substitution: &RsPsiSubstitution,
    member_generator: MembersGenerator,
    keyword: Option<&SyntaxElement>,
) -> LookupElement {
    todo!()
}

fn complete_constant(
    db: &RoverDb,
    target: &PsiNode<RsConstant>,
    impl_: &PsiNode<RsImplItem>,
    member_generator: MembersGenerator,
    keyword: Option<&SyntaxElement>,
) -> LookupElement {
    todo!()
}

fn complete_type(
    db: &RoverDb,
    target: &PsiNode<RsTypeAlias>,
    member_generator: MembersGenerator,
    keyword: Option<&SyntaxElement>,
) -> LookupElement {
    todo!()
}

fn complete_function(
    db: &RoverDb,
    target: &PsiNode<RsFunction>,
    impl_: &PsiNode<RsImplItem>,
    substitution: &RsPsiSubstitution,
    member_generator: MembersGenerator,
    keyword: Option<&SyntaxElement>,
) -> LookupElement {
    todo!()
}

/// Reformats the text of `element` and returns the element at its place afterwards.
fn reformat(editor: &mut Editor, db: &RoverDb, element: &AnyRsElement) -> Option<AnyRsElement> {
    todo!()
}

/// Runs a template with a single segment over `element`.
fn run_template(editor: &mut Editor, db: &RoverDb, element: &AnyRsElement) {
    todo!()
}

/// `text` without the leading `keyword` that was typed before the caret.
fn remove_prefix(text: &str, keyword: Option<&SyntaxElement>) -> String {
    todo!()
}
