//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/RsDeclarationRangeHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::*;
use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsEnumItem, RsFunction, RsImplItem, RsMacro, RsModItem, RsStructItem, RsTraitItem,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};

/// Computes the part of a declaration that is shown as its signature, e.g. in the implementation
/// preview: from the keyword up to the body.
pub trait DeclarationRangeHandler<T: AstNode> {
    fn declaration_range(&self, db: &RoverDb, container: &PsiNode<T>) -> TextRange;
}

pub struct RsStructItemDeclarationRangeHandler;

impl DeclarationRangeHandler<RsStructItem> for RsStructItemDeclarationRangeHandler {
    fn declaration_range(&self, db: &RoverDb, container: &PsiNode<RsStructItem>) -> TextRange {
        let item = container.syntax_node(db);
        let keyword = item
            .struct_()
            .or_else(|| support::token(item.syntax(), SyntaxKind::UNION.raw()));
        let start = keyword.map_or_else(|| item.syntax().text_range(), |it| it.text_range());
        let body = item.block_fields().map(|it| it.syntax().clone());
        TextRange::new(start.start(), end_before_body(item.syntax(), body))
    }
}

pub struct RsTraitItemDeclarationRangeHandler;

impl DeclarationRangeHandler<RsTraitItem> for RsTraitItemDeclarationRangeHandler {
    fn declaration_range(&self, db: &RoverDb, container: &PsiNode<RsTraitItem>) -> TextRange {
        let item = container.syntax_node(db);
        let start = item
            .trait_()
            .map_or_else(|| item.syntax().text_range(), |it| it.text_range());
        let body = item.members().map(|it| it.syntax().clone());
        TextRange::new(start.start(), end_before_body(item.syntax(), body))
    }
}

pub struct RsImplItemDeclarationRangeHandler;

impl DeclarationRangeHandler<RsImplItem> for RsImplItemDeclarationRangeHandler {
    fn declaration_range(&self, db: &RoverDb, container: &PsiNode<RsImplItem>) -> TextRange {
        let item = container.syntax_node(db);
        let start = item
            .impl_()
            .map_or_else(|| item.syntax().text_range(), |it| it.text_range());
        let body = item.members().map(|it| it.syntax().clone());
        TextRange::new(start.start(), end_before_body(item.syntax(), body))
    }
}

pub struct RsEnumItemDeclarationRangeHandler;

impl DeclarationRangeHandler<RsEnumItem> for RsEnumItemDeclarationRangeHandler {
    fn declaration_range(&self, db: &RoverDb, container: &PsiNode<RsEnumItem>) -> TextRange {
        let item = container.syntax_node(db);
        let start = item
            .enum_()
            .map_or_else(|| item.syntax().text_range(), |it| it.text_range());
        let body = item.enum_body().map(|it| it.syntax().clone());
        TextRange::new(start.start(), end_before_body(item.syntax(), body))
    }
}

pub struct RsModItemDeclarationRangeHandler;

impl DeclarationRangeHandler<RsModItem> for RsModItemDeclarationRangeHandler {
    fn declaration_range(&self, db: &RoverDb, container: &PsiNode<RsModItem>) -> TextRange {
        let item = container.syntax_node(db);
        let start = item
            .mod_()
            .map_or_else(|| item.syntax().text_range(), |it| it.text_range());
        let end = item
            .identifier()
            .map_or_else(|| item.syntax().text_range(), |it| it.text_range());
        TextRange::new(start.start(), end.end())
    }
}

pub struct RsFunctionDeclarationRangeHandler;

impl DeclarationRangeHandler<RsFunction> for RsFunctionDeclarationRangeHandler {
    fn declaration_range(&self, db: &RoverDb, container: &PsiNode<RsFunction>) -> TextRange {
        let item = container.syntax_node(db);
        let start = item
            .fn_()
            .map_or_else(|| item.syntax().text_range(), |it| it.text_range());
        let body = container.block(db).map(|it| it.syntax(db));
        TextRange::new(start.start(), end_before_body(item.syntax(), body))
    }
}

pub struct RsMacroDeclarationRangeHandler;

impl DeclarationRangeHandler<RsMacro> for RsMacroDeclarationRangeHandler {
    fn declaration_range(&self, db: &RoverDb, container: &PsiNode<RsMacro>) -> TextRange {
        let item = container.syntax_node(db);
        item.identifier()
            .map_or_else(|| item.syntax().text_range(), |it| it.text_range())
    }
}

fn end_before_body(container: &SyntaxNode, body: Option<SyntaxNode>) -> TextSize {
    body.and_then(|body| SyntaxElement::from(body).get_prev_non_comment_sibling())
        .map_or_else(|| container.text_range(), |it| it.text_range())
        .end()
}
