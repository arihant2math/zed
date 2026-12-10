//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddTypeFix.kt

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::injected::current_root;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsTypeReference;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::add_remaining_arms_fix::{commit_syntax_edit, reformat_ranges};
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::utils::template::EditorExtExt;

/// Adds a type ascription `: Type` after an element and lets the user edit the type.
#[derive(Debug, Clone)]
pub struct AddTypeFix {
    anchor: SyntaxElement,
    type_text: String,
}

impl AddTypeFix {
    pub fn new(db: &RoverDb, anchor: SyntaxElement, ty: &Ty) -> AddTypeFix {
        AddTypeFix {
            anchor,
            type_text: ty.render_insertion_safe_default(db),
        }
    }
}

impl RsQuickFixBase for AddTypeFix {
    type Element = SyntaxElement;

    fn element(&self) -> &SyntaxElement {
        &self.anchor
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.type", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.type", &[&self.type_text])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &SyntaxElement) {
        let db = ctx.db;
        let factory = RsPsiFactory::new();
        let Some(parent) = element.parent() else {
            return;
        };
        let Some(type_) = factory.try_create_type(&self.type_text) else {
            tracing::error!("cannot create a type from `{}`", self.type_text);
            return;
        };

        let root = parent.root();
        let colon = factory.create_colon();
        let inserted_len = TextSize::of(colon.text()) + type_.syntax().text_range().len();
        let inserted_in_tree = TextRange::at(element.text_range().end(), inserted_len);

        let mut editor = SyntaxEditor::new(parent.clone());
        editor.insert_all_after(
            element.clone(),
            vec![
                SyntaxElement::Token(colon),
                SyntaxElement::Node(type_.syntax().clone()),
            ],
        );
        let committed = match commit_syntax_edit(ctx, editor) {
            Ok(committed) => committed,
            Err(error) => {
                tracing::error!("cannot add a type: {error}");
                return;
            }
        };
        let range = match committed.inserted.first() {
            Some(&inserted) => {
                let marker = ctx
                    .editor()
                    .map(|editor| editor.create_range_marker(inserted));
                if let Err(error) = reformat_ranges(ctx, committed.file_id, &committed.inserted) {
                    tracing::error!("cannot reformat the added type: {error}");
                }
                let Some(editor) = ctx.editor() else {
                    return;
                };
                let range = marker.and_then(|marker| {
                    let range = editor.marker_range(marker);
                    editor.dispose_range_marker(marker);
                    range
                });
                range.unwrap_or(inserted)
            }
            // The code of an injected file is not reformatted
            None => inserted_in_tree,
        };
        let Some(editor) = ctx.editor() else {
            return;
        };
        let Some(root) = current_root(db, &root) else {
            return;
        };
        let parent = match root.covering_element(range) {
            SyntaxElement::Node(node) => node,
            SyntaxElement::Token(token) => match token.parent() {
                Some(parent) => parent,
                None => return,
            },
        };
        let Some(inserted_type) = parent
            .children()
            .filter(|child| child.text_range().end() == range.end())
            .find_map(RsTypeReference::cast)
        else {
            return;
        };
        editor.build_and_run_template(
            db,
            &PsiNode::new(RsNode::from(parent)),
            [PsiNode::new(inserted_type)],
            None,
        );
    }
}
