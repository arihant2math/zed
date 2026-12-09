//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/InitializeWithDefaultValueFix.kt

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode, RsElement};
use rover_core::psi::ext::RsElementExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::KnownItemsRsElementExt;
use rover_core::types::extensions::{ExtensionsRsExprExt, ExtensionsRsPatBindingExt};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsLetDecl, RsPat, RsPatBinding};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::utils::rs_default_value_builder::RsDefaultValueBuilder;
use crate::utils::template::EditorExtExt;

/// Initializes an uninitialized variable declared by `let x;` with a default value of its type
/// and lets the user edit it.
#[derive(Debug, Clone)]
pub struct InitializeWithDefaultValueFix {
    element: AnyRsElement,
}

impl InitializeWithDefaultValueFix {
    fn new(element: AnyRsElement) -> InitializeWithDefaultValueFix {
        InitializeWithDefaultValueFix { element }
    }

    /// The fix for a use of a variable, `element`, declared by a `let` with a single binding
    /// and no initializer.
    pub fn create_if_compatible(
        db: &RoverDb,
        element: &AnyRsElement,
    ) -> Option<InitializeWithDefaultValueFix> {
        let (_, declaration) = find_declaration(db, element)?;
        let declaration = declaration?.syntax_node(db);
        if !matches!(declaration.pat(), Some(RsPat::PatIdent(_)))
            || declaration.semicolon().is_none()
        {
            return None;
        }
        Some(InitializeWithDefaultValueFix::new(element.clone()))
    }
}

impl RsQuickFixBase for InitializeWithDefaultValueFix {
    type Element = AnyRsElement;

    fn element(&self) -> &AnyRsElement {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.initialize.with.default.value", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsElement) {
        let db = ctx.db;
        let Some((pat_binding, Some(declaration))) = find_declaration(db, element) else {
            return;
        };
        let let_decl = declaration.syntax_node(db);
        let Some(semicolon) = let_decl.semicolon() else {
            return;
        };
        let Some(file_id) = let_decl.syntax().file_id() else {
            return;
        };
        let Some(containing_mod) = declaration.containing_mod(db) else {
            return;
        };
        let factory = RsPsiFactory::new();
        let init_expr = RsDefaultValueBuilder::new(
            db,
            declaration.known_items(db),
            containing_mod,
            factory,
            true,
        )
        .build_for(
            &pat_binding.type_(db),
            &element.get_local_variable_visible_bindings(db),
        );

        let separated = semicolon
            .prev_sibling_or_token()
            .is_some_and(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw());
        let mut new_elements: Vec<SyntaxElement> = Vec::new();
        if !separated {
            new_elements.push(factory.create_whitespace(" ").into());
        }
        if let_decl.eq().is_none() {
            new_elements.push(factory.create_eq().into());
            new_elements.push(factory.create_whitespace(" ").into());
        }
        let prefix_len: TextSize = new_elements
            .iter()
            .map(|it| TextSize::of(it.text().as_str()))
            .sum();
        let init_range = TextRange::at(
            semicolon.text_range().start() + prefix_len,
            init_expr.syntax().text_range().len(),
        );
        new_elements.push(init_expr.syntax().clone().into());

        let mut editor = SyntaxEditor::new(let_decl.syntax().clone());
        editor.insert_all_before(semicolon, new_elements);
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot initialize the variable: {error}");
            return;
        }
        if ctx.editor.is_none() {
            return;
        }
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot initialize the variable: {error}");
            return;
        }
        let Some((declaration, added_init_expr)) = added_init_expr(db, file_id, init_range) else {
            return;
        };
        if let Some(editor) = ctx.editor() {
            editor.build_and_run_template(db, &declaration, [added_init_expr], None);
        }
    }
}

/// The binding the variable `element` refers to and the `let` declaring it.
fn find_declaration(
    db: &RoverDb,
    element: &AnyRsElement,
) -> Option<(PsiNode<RsPatBinding>, Option<PsiNode<RsLetDecl>>)> {
    let variable = element.ancestor_or_self::<PsiNode<RsExpr>>(db)?;
    let pat_binding = variable.declaration(db)?.cast::<PsiNode<RsPatBinding>>()?;
    let declaration = pat_binding.ancestor_or_self::<PsiNode<RsLetDecl>>(db);
    Some((pat_binding, declaration))
}

/// The `let` declaration and the initializer expression found at `range` in the file after
/// the edit.
fn added_init_expr(
    db: &RoverDb,
    file_id: rover_base::ids::FileId,
    range: TextRange,
) -> Option<(PsiNode<RsLetDecl>, PsiNode<RsExpr>)> {
    let root = db.rust_syntax(file_id)?;
    let element = root.covering_element(range);
    let node = element.as_node().cloned().or_else(|| element.parent())?;
    let expr = node
        .ancestors()
        .take_while(|it| it.text_range() == range)
        .filter_map(RsExpr::cast)
        .last()?;
    let declaration = expr.syntax().ancestors().find_map(RsLetDecl::cast)?;
    Some((PsiNode::new(declaration), PsiNode::new(expr)))
}
