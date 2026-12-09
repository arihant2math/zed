//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddAsyncAttributeFix.kt

use rover_base::bundle::RsBundle;
use rover_core::import::rs_import_helper::RsImportHelper;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{AnyRsQualifiedNamedElement, RsElementExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::known_items::KnownItemsRsElementExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::utils::import::ImportUtilsImportCandidateExt;

/// Adds `#[async_recursion]` to a recursive async function and imports the attribute.
#[derive(Debug, Clone)]
pub struct AddAsyncRecursionAttributeFix {
    function: PsiNode<RsFunction>,
}

impl AddAsyncRecursionAttributeFix {
    fn new(function: PsiNode<RsFunction>) -> AddAsyncRecursionAttributeFix {
        AddAsyncRecursionAttributeFix { function }
    }

    /// The fix for `function` if its crate depends on `async_recursion`.
    pub fn create_if_compatible(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
    ) -> Option<AddAsyncRecursionAttributeFix> {
        let context = AnyRsElement::from(function.clone());
        AddAsyncRecursionAttributeFix::has_async_recursion_dependency(db, &context)
            .then(|| AddAsyncRecursionAttributeFix::new(function.clone()))
    }

    fn has_async_recursion_dependency(db: &RoverDb, context: &AnyRsElement) -> bool {
        context
            .containing_crate(db)
            .dependencies()
            .iter()
            .any(|dependency| dependency.norm_name == "async_recursion")
    }
}

impl RsQuickFixBase for AddAsyncRecursionAttributeFix {
    type Element = PsiNode<RsFunction>;

    fn element(&self) -> &PsiNode<RsFunction> {
        &self.function
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.async.recursion.attribute", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsFunction>) {
        let db = ctx.db;
        let Some(proc_macro) = element.known_items(db).find_item::<PsiNode<RsFunction>>(
            db,
            "async_recursion::async_recursion",
            false,
        ) else {
            return;
        };
        let Some(proc_macro) = AnyRsQualifiedNamedElement::from_psi_node(proc_macro.psi()) else {
            return;
        };

        let function = element.syntax(db);
        let mut editor = SyntaxEditor::new(function.clone());
        RsImportHelper::import_element(db, element, proc_macro, &mut |candidate| {
            candidate.import(db, &mut editor, element)
        });

        let factory = RsPsiFactory::new();
        let attr = factory.create_outer_attr("async_recursion");
        if let Some(first) = function.first_child_or_token() {
            let indent = line_indent(&function);
            editor.insert_all_before(
                first,
                vec![
                    attr.syntax().clone().into(),
                    factory.create_whitespace(&format!("\n{indent}")).into(),
                ],
            );
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot add the `async_recursion` attribute: {error}");
        }
    }
}

/// The indentation of the line `node` starts on, if it is the first thing on the line.
fn line_indent(node: &rover_syntax::red::SyntaxNode) -> String {
    match node.prev_sibling_or_token() {
        Some(SyntaxElement::Token(token)) if token.kind() == SyntaxKind::WHITE_SPACE.raw() => token
            .text()
            .rsplit_once('\n')
            .map_or(String::new(), |(_, indent)| indent.to_owned()),
        _ => String::new(),
    }
}
