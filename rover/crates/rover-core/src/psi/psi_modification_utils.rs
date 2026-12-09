//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/PsiModificationUtils.kt

use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_type::RS_COMMENTS;

use crate::psi::element::RsElement;
use crate::psi::rs_psi_factory::RsPsiFactory;

/// Adds a comma after the last of `xs` unless it is already followed by one.
pub fn ensure_trailing_comma(db: &RoverDb, editor: &mut SyntaxEditor, xs: &[impl RsElement]) {
    let Some(last) = xs.last() else {
        return;
    };
    let last = last.syntax(db);
    let next = std::iter::successors(
        last.next_sibling_or_token(),
        SyntaxElement::next_sibling_or_token,
    )
    .find(|it| it.kind() != SyntaxKind::WHITE_SPACE.raw() && !RS_COMMENTS.contains(it.kind()));
    if next.is_some_and(|it| it.kind() == SyntaxKind::COMMA.raw()) {
        return;
    }
    editor.insert_after(last, RsPsiFactory::new().create_comma());
}
