//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extraxtExpressionUtils.kt

use rover_base::text::TextSize;
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, PsiElement, PsiNode, RsElement, RsNode,
};
use rover_core::psi::ext::RsReferenceElement;
use rover_core::psi::rs_file::RsFile;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBinaryOp, RsBlock, RsExpr, RsExternCrateItem, RsFieldLookup, RsIndexExpr, RsLabel,
    RsLifetime, RsMacroBodyIdent, RsMacroBodyQuoteIdent, RsMacroReference, RsMethodCall,
    RsModDeclItem, RsPatBinding, RsPatFieldFull, RsPath, RsStructLiteralField,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_type::RS_COMMENTS;

use crate::framework::editor::Editor;
use crate::utils::search_by_offset::{find_expression_at_caret, find_expression_in_range};

/// The expressions the introduce refactorings can extract: the expression in the selection if
/// there is one, otherwise the expression at the caret and its ancestors up to the enclosing
/// block, except path expressions.
pub fn find_candidate_expressions_to_extract(
    db: &RoverDb,
    editor: &Editor,
    file: &RsFile,
) -> Vec<PsiNode<RsExpr>> {
    if let Some(selection) = editor.selection_range() {
        return find_expression_in_range(db, file, selection.start(), selection.end())
            .into_iter()
            .collect();
    }
    let Some(expr) = find_expression_at_caret(db, file, editor.caret_offset()) else {
        return Vec::new();
    };
    expr.ancestors(db)
        .take_while(|it| it.cast::<RsBlock>().is_none())
        .filter(|it| it.kind() != SyntaxKind::PATH_EXPR)
        .filter_map(|it| it.cast::<RsExpr>())
        .collect()
}

/// The occurrences of `expr` in its enclosing block (or item outside of functions), all of
/// which are replaced if the user chooses to replace all of them.
pub fn find_occurrences(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Vec<PsiNode<RsExpr>> {
    if let Some(block) = expr.ancestor_or_self::<PsiNode<RsBlock>>(db) {
        return find_occurrences_with_parent(db, &block, expr);
    }
    match expr.ancestor_or_self::<AnyRsItemElement>(db) {
        Some(item) => find_occurrences_with_parent(db, &item, expr),
        None => Vec::new(),
    }
}

/// The expressions inside `parent` equivalent to `expr`, not looking into found occurrences.
pub fn find_occurrences_with_parent(
    db: &RoverDb,
    parent: &impl RsElement,
    expr: &PsiNode<RsExpr>,
) -> Vec<PsiNode<RsExpr>> {
    let expr = expr.syntax(db);
    let mut occurrences = Vec::new();
    collect_occurrences(db, &parent.syntax(db), &expr, &mut occurrences);
    occurrences
}

fn collect_occurrences(
    db: &RoverDb,
    parent: &SyntaxNode,
    expr: &SyntaxNode,
    occurrences: &mut Vec<PsiNode<RsExpr>>,
) {
    for child in parent.children() {
        match RsExpr::cast(child.clone()) {
            Some(candidate) if are_elements_equivalent(db, expr, &child) => {
                occurrences.push(PsiNode::new(candidate));
            }
            _ => collect_occurrences(db, &child, expr, occurrences),
        }
    }
}

/// Moves the caret of `editor` to the name of the first binding in `element` (to the start of
/// the document if there is none) and returns the binding.
pub fn move_editor_to_name_element<E: PsiElement>(
    db: &RoverDb,
    editor: &mut Editor,
    element: Option<&E>,
) -> Option<PsiNode<RsPatBinding>> {
    let name = element.and_then(|it| it.find_binding(db));
    let offset = name
        .as_ref()
        .and_then(|it| it.syntax_node(db).identifier())
        .map_or(TextSize::new(0), |it| it.text_range().start());
    editor.move_caret_to_offset(offset);
    name
}

pub trait ExtraxtExpressionUtilsExt: PsiElement {
    /// The first binding among the descendants of the element.
    fn find_binding(&self, db: &RoverDb) -> Option<PsiNode<RsPatBinding>>;
}

impl<T: PsiElement + ?Sized> ExtraxtExpressionUtilsExt for T {
    fn find_binding(&self, db: &RoverDb) -> Option<PsiNode<RsPatBinding>> {
        self.descendant_of_type_strict(db)
    }
}

/// Whether the syntax trees `element1` and `element2` are structurally the same, ignoring
/// whitespace and comments, with references that resolve to the same element, IntelliJ's
/// `PsiEquivalenceUtil.areElementsEquivalent`.
fn are_elements_equivalent(db: &RoverDb, element1: &SyntaxNode, element2: &SyntaxNode) -> bool {
    if element1 == element2 {
        return true;
    }
    if element1.kind() != element2.kind() {
        return false;
    }
    let children1 = significant_children(element1);
    let children2 = significant_children(element2);
    if children1.len() != children2.len() {
        return false;
    }
    for (child1, child2) in children1.iter().zip(&children2) {
        let equivalent = match (child1, child2) {
            (SyntaxElement::Node(node1), SyntaxElement::Node(node2)) => {
                are_elements_equivalent(db, node1, node2)
            }
            (SyntaxElement::Token(token1), SyntaxElement::Token(token2)) => {
                token1.kind() == token2.kind() && token1.text() == token2.text()
            }
            _ => false,
        };
        if !equivalent {
            return false;
        }
    }
    if children1.is_empty() && element1.text() != element2.text() {
        return false;
    }
    match (
        resolve_reference(db, element1),
        resolve_reference(db, element2),
    ) {
        (Some(resolved1), Some(resolved2)) => resolved1 == resolved2,
        (None, _) => true,
        (Some(_), None) => false,
    }
}

fn significant_children(node: &SyntaxNode) -> Vec<SyntaxElement> {
    node.children_with_tokens()
        .filter(|it| it.kind() != SyntaxKind::WHITE_SPACE.raw() && !RS_COMMENTS.contains(it.kind()))
        .collect()
}

/// What the reference of `node` resolves to; `None` if the node has no reference.
fn resolve_reference(db: &RoverDb, node: &SyntaxNode) -> Option<Option<AnyRsElement>> {
    let psi = PsiNode::new(RsNode::from(node.clone()));
    macro_rules! resolve_as {
        ($($node:ty),* $(,)?) => {
            $(
                if let Some(element) = psi.cast::<$node>() {
                    return element.reference(db).map(|it| it.resolve(db));
                }
            )*
        };
    }
    resolve_as!(
        RsPath,
        RsMethodCall,
        RsFieldLookup,
        RsStructLiteralField,
        RsPatBinding,
        RsPatFieldFull,
        RsLabel,
        RsLifetime,
        RsBinaryOp,
        RsIndexExpr,
        RsModDeclItem,
        RsExternCrateItem,
        RsMacroReference,
        RsMacroBodyIdent,
        RsMacroBodyQuoteIdent,
    );
    None
}
