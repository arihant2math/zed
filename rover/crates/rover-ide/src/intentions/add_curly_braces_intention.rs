//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddCurlyBracesIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsReferenceElementBase, RsUseSpeckExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsPath, RsUseItem, RsUseSpeck};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::EditorExt;
use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Wraps the last segment of a use item in curly braces: `use std::mem;` becomes
/// `use std::{mem};`.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddCurlyBracesIntention;

#[derive(Debug, Clone)]
pub struct AddCurlyBracesIntentionContext {
    pub use_speck: PsiNode<RsUseSpeck>,
    pub path: PsiNode<RsPath>,
    pub semicolon: SyntaxToken,
}

impl RsElementBaseIntentionAction for AddCurlyBracesIntention {
    type Ctx = AddCurlyBracesIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.curly.braces", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddCurlyBracesIntentionContext> {
        let use_item = element.parent_ancestors().find_map(RsUseItem::cast)?;
        let semicolon = use_item.semicolon()?;
        let use_speck = PsiNode::new(use_item.use_speck()?);
        let path = PsiNode::new(use_speck.syntax_node(db).path()?);
        if use_speck.syntax_node(db).use_group().is_some() || use_speck.is_star_import(db) {
            return None;
        }
        Some(AddCurlyBracesIntentionContext {
            use_speck,
            path,
            semicolon,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddCurlyBracesIntentionContext) {
        let db = ctx.db;
        let use_speck = applicable.use_speck.syntax_node(db);
        let path = applicable.path.syntax_node(db);
        let identifier = applicable
            .path
            .reference_name_element(db)
            .map(|name| name.text().to_owned())
            .unwrap_or_default();

        // Create a new use speck that contains a use group that we can use.
        // Then extract from it the use group and the double colon.
        let factory = RsPsiFactory::new();
        let new_use_speck = factory.create_use_speck(&format!("dummy::{{{identifier}}}"));
        let alias = use_speck.alias();

        // If there was an alias before, insert it into the new use group item
        let new_use_speck = match &alias {
            Some(alias) => {
                let Some(new_use_speck) = with_alias(&factory, &new_use_speck, alias.syntax())
                else {
                    return;
                };
                new_use_speck
            }
            None => new_use_speck,
        };
        let (Some(new_group), Some(new_colon_colon)) =
            (new_use_speck.use_group(), new_use_speck.coloncolon())
        else {
            return;
        };

        let Some(semicolon_parent) = applicable.semicolon.parent() else {
            return;
        };
        let use_item_offset = semicolon_parent.text_range().start();
        let mut editor = SyntaxEditor::new(use_speck.syntax().clone());

        // Remove the identifier from the path by replacing it with its subpath
        match path.path() {
            Some(qualifier) => editor.replace(path.syntax().clone(), qualifier.syntax().clone()),
            None => editor.delete(path.syntax().clone()),
        }

        // Delete the alias of the identifier, if any
        if let Some(alias) = &alias {
            if let Some(space) = alias
                .syntax()
                .prev_sibling_or_token()
                .filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
            {
                editor.delete(space);
            }
            editor.delete(alias.syntax().clone());
        }

        // Insert the double colon and use group into the use speck
        editor.append_child(use_speck.syntax(), new_colon_colon);
        editor.append_child(use_speck.syntax(), new_group.syntax().clone());

        let Some(file_id) = editor.root().file_id() else {
            return;
        };
        if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
            tracing::error!("cannot add curly braces: {error}");
            return;
        }

        let Some(root) = db.rust_syntax(file_id) else {
            return;
        };
        let Some(new_use_item) = root
            .token_at_offset(use_item_offset)
            .right_biased()
            .and_then(|token| token.parent_ancestors().find_map(RsUseItem::cast))
        else {
            return;
        };
        let Some(semicolon) = new_use_item.semicolon() else {
            return;
        };
        if let Some(editor) = ctx.editor() {
            let context = PsiNode::new(new_use_item);
            editor.move_caret_to_offset_with_context(
                db,
                &context,
                semicolon.text_range().start() - 1.into(),
            );
        }
    }
}

/// `speck` (`dummy::{name}`) with `alias` added to the use speck in its use group:
/// `dummy::{name as alias}`.
fn with_alias(
    factory: &RsPsiFactory,
    speck: &RsUseSpeck,
    alias: &rover_syntax::red::SyntaxNode,
) -> Option<RsUseSpeck> {
    let item = speck.use_group()?.use_speck_list().next()?;
    let last = item.syntax().last_child_or_token()?;
    let mut editor = SyntaxEditor::new(speck.syntax().clone());
    editor.insert_all_after(
        last,
        vec![
            SyntaxElement::from(factory.create_whitespace(" ")),
            SyntaxElement::from(alias.clone()),
        ],
    );
    let root = editor.finish().ok()?.new_root;
    root.descendants().find_map(RsUseSpeck::cast)
}

#[cfg(test)]
mod tests {
    use rover_base::text::TextSize;
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;
    use crate::framework::action::{IntentionAction, find_applicable_intention};

    fn apply(before: &str) -> Option<String> {
        let (head, tail) = before.split_once("<caret>").unwrap();
        let text = format!("{head}{tail}");
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let mut editor = Editor::for_file(&db, file_id).unwrap();
        editor.move_caret_to_offset(TextSize::of(head));
        let intention: &dyn IntentionAction = &AddCurlyBracesIntention;
        let applicable = find_applicable_intention(&db, &editor, &root, intention)?;
        let mut ctx = ActionContext::new(&db).with_editor(&mut editor);
        intention.invoke(&mut ctx, applicable);
        let caret = ctx.editor().unwrap().caret_offset();
        let mut result = editor.text().to_owned();
        result.insert_str(usize::from(caret), "<caret>");
        Some(result)
    }

    #[test]
    fn wraps_last_segment() {
        assert_eq!(
            apply("use std::m<caret>em;").unwrap(),
            "use std::{mem<caret>};"
        );
        assert_eq!(
            apply("use super<caret>::qux;").unwrap(),
            "use super::{qux<caret>};"
        );
        assert_eq!(
            apply("use foo::bar::<caret>baz::qux;").unwrap(),
            "use foo::bar::baz::{qux<caret>};"
        );
    }

    #[test]
    fn keeps_alias_inside_group() {
        assert_eq!(
            apply("use std::mem as mem<caret>ory;").unwrap(),
            "use std::{mem as memory<caret>};"
        );
    }

    #[test]
    fn keeps_surrounding_item_parts() {
        assert_eq!(
            apply("#[macro_use] pub use /*comment*/ std::me<caret>m;").unwrap(),
            "#[macro_use] pub use /*comment*/ std::{mem<caret>};"
        );
    }

    #[test]
    fn wraps_root_path() {
        assert_eq!(apply("use ::foo<caret>;").unwrap(), "use ::{foo<caret>};");
        assert_eq!(apply("use foo<caret>;").unwrap(), "use ::{foo<caret>};");
    }

    #[test]
    fn wraps_missing_segment() {
        assert_eq!(apply("use std::<caret>;").unwrap(), "use std::{<caret>};");
    }

    #[test]
    fn is_not_available_for_groups_and_globs() {
        assert!(apply("use foo::*<caret>;").is_none());
        assert!(apply("use foo::{bar<caret>};").is_none());
    }
}
