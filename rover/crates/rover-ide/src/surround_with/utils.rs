//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/surroundWith/utils.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsBlock;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

pub trait UtilsExt {
    /// Inserts the range from the first to the last of `statements` before the closing brace,
    /// on a line of its own.
    fn add_statements(&self, db: &RoverDb, editor: &mut SyntaxEditor, statements: &[SyntaxElement]);

    /// Inserts `statement` before the closing brace, on a line of its own.
    fn add_statement(&self, db: &RoverDb, editor: &mut SyntaxEditor, statement: SyntaxElement);
}

impl UtilsExt for PsiNode<RsBlock> {
    fn add_statements(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        statements: &[SyntaxElement],
    ) {
        let (Some(first), Some(last)) = (statements.first(), statements.last()) else {
            return;
        };
        let factory = RsPsiFactory::new();
        let mut new = vec![factory.create_whitespace("\n    ").into()];
        new.extend(sibling_range(first, last));
        new.push(factory.create_newline().into());
        insert_before_rbrace(db, self, editor, new);
    }

    fn add_statement(&self, db: &RoverDb, editor: &mut SyntaxEditor, statement: SyntaxElement) {
        let factory = RsPsiFactory::new();
        let has_newline_before_rbrace = self
            .syntax_node(db)
            .rbrace()
            .and_then(|rbrace| rbrace.prev_sibling_or_token())
            .is_some_and(|prev| {
                prev.kind() == SyntaxKind::WHITE_SPACE.raw() && prev.text().contains('\n')
            });
        let mut new = Vec::new();
        if !has_newline_before_rbrace {
            new.push(factory.create_newline().into());
        }
        new.push(statement);
        new.push(factory.create_newline().into());
        insert_before_rbrace(db, self, editor, new);
    }
}

fn sibling_range(first: &SyntaxElement, last: &SyntaxElement) -> Vec<SyntaxElement> {
    let mut range = vec![first.clone()];
    let mut current = first.clone();
    while current != *last {
        let Some(next) = current.next_sibling_or_token() else {
            break;
        };
        range.push(next.clone());
        current = next;
    }
    range
}

fn insert_before_rbrace(
    db: &RoverDb,
    block: &PsiNode<RsBlock>,
    editor: &mut SyntaxEditor,
    new: Vec<SyntaxElement>,
) {
    let node = block.syntax_node(db);
    match node.rbrace() {
        Some(rbrace) => editor.insert_all_before(rbrace, new),
        None => {
            for element in new {
                editor.append_child(node.syntax(), element);
            }
        }
    }
}
