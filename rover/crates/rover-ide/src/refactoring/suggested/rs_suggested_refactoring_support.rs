//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/suggested/RsSuggestedRefactoringSupport.kt

use rover_base::text::TextRange;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::RsNameIdentifierOwner;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsAlias, RsConstParameter, RsConstant, RsEnumItem, RsEnumVariant, RsExternCrateItem,
    RsFunction, RsLabelDecl, RsLifetime, RsLifetimeParameter, RsMacro, RsMacro2, RsMacroBinding,
    RsModDeclItem, RsModItem, RsNamedFieldDecl, RsPatBinding, RsSelfParameter, RsStructItem,
    RsTraitAlias, RsTraitItem, RsTypeAlias, RsTypeParameter, RsValueParameterList,
};
use rover_syntax::red::SyntaxToken;
use unicode_ident::{is_xid_continue, is_xid_start};

use crate::framework::suggested_refactoring::{
    SuggestedRefactoringAvailability, SuggestedRefactoringExecution,
    SuggestedRefactoringStateChanges, SuggestedRefactoringSupport,
};
use crate::refactoring::suggested::{
    RsSuggestedRefactoringAvailability, RsSuggestedRefactoringExecution,
    RsSuggestedRefactoringStateChanges,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct RsSuggestedRefactoringSupport;

impl SuggestedRefactoringSupport for RsSuggestedRefactoringSupport {
    fn availability(&self) -> Box<dyn SuggestedRefactoringAvailability> {
        Box::new(RsSuggestedRefactoringAvailability::new(*self))
    }

    fn execution(&self) -> Box<dyn SuggestedRefactoringExecution> {
        Box::new(RsSuggestedRefactoringExecution::new(*self))
    }

    fn state_changes(&self) -> Box<dyn SuggestedRefactoringStateChanges> {
        Box::new(RsSuggestedRefactoringStateChanges::new(*self))
    }

    fn imports_range(&self, _db: &RoverDb, _file: &RsFileBase) -> Option<TextRange> {
        None
    }

    fn is_anchor(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        match element.kind() {
            // May return true for const pat binding since we can't distinguish them
            // without name resolution, which is forbidden here.
            // Refactoring for constants is suppressed by `RsSuggestedRefactoringAvailability`.
            SyntaxKind::PAT_BINDING => {
                element
                    .parent(db)
                    .is_some_and(|parent| parent.kind() == SyntaxKind::PAT_IDENT)
                    && element
                        .ancestor_strict::<PsiNode<RsValueParameterList>>(db)
                        .is_none()
            }
            kind => is_name_identifier_owner(kind),
        }
    }

    fn is_identifier_part(&self, c: char) -> bool {
        is_xid_start(c)
    }

    fn is_identifier_start(&self, c: char) -> bool {
        is_xid_continue(c)
    }

    fn name_range(&self, db: &RoverDb, anchor: &PsiNode<RsNode>) -> Option<TextRange> {
        name_identifier(db, anchor).map(|identifier| identifier.text_range())
    }

    fn signature_range(&self, db: &RoverDb, anchor: &PsiNode<RsNode>) -> Option<TextRange> {
        if let Some(function) = anchor.cast::<RsFunction>() {
            let start = function.syntax_node(db).identifier()?;
            let end = function
                .syntax_node(db)
                .value_parameter_list()
                .and_then(|list| list.syntax().last_child_or_token())
                .map_or_else(|| start.text_range(), |last| last.text_range());
            return Some(TextRange::new(start.text_range().start(), end.end()));
        }
        name_identifier(db, anchor).map(|identifier| identifier.text_range())
    }
}

macro_rules! name_identifier_owners {
    ($($node:ty),+ $(,)?) => {
        fn is_name_identifier_owner(kind: SyntaxKind) -> bool {
            $(<$node as AstNode>::can_cast(kind.raw()))||+
        }

        /// The name identifier of `element` if it is an `RsNameIdentifierOwner`.
        fn name_identifier(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<SyntaxToken> {
            $(
                if let Some(it) = element.cast::<$node>() {
                    return RsNameIdentifierOwner::name_identifier(&it, db);
                }
            )+
            None
        }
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
