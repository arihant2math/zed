//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/RemoveCurlyBracesIntention.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextSize;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsUseGroupExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsAlias, RsPath, RsUseGroup, RsUseSpeck};
use rover_syntax::red::{Direction, SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::psi_modification_util::PsiModificationUtil;

/// Removes the curly braces around a group with a single item: `use std::{mem};` becomes
/// `use std::mem;`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RemoveCurlyBracesIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RemoveCurlyBracesIntentionContext {
    pub path: PsiNode<RsPath>,
    pub use_group: PsiNode<RsUseGroup>,
    pub name: String,
}

impl RsElementBaseIntentionAction for RemoveCurlyBracesIntention {
    type Ctx = RemoveCurlyBracesIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.curly.braces", &[])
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
    ) -> Option<RemoveCurlyBracesIntentionContext> {
        element.parent_ancestors().find_map(|ancestor| {
            let speck = RsUseSpeck::cast(ancestor)?;
            RemoveCurlyBracesIntention::create_context_if_compatible(db, &PsiNode::new(speck))
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: RemoveCurlyBracesIntentionContext) {
        // Save the cursor position, adjusting for curly brace removal
        let new_offset = ctx.editor().map(|editor| {
            let caret = editor.caret_offset();
            let group_range = applicable.use_group.text_range();
            if caret < group_range.start() {
                caret
            } else if caret < group_range.end() {
                caret - TextSize::new(1)
            } else {
                caret - TextSize::new(2)
            }
        });

        RemoveCurlyBracesIntention::remove_curly_braces_from_use_speck(ctx, &applicable);
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot remove curly braces: {error}");
            return;
        }

        if let (Some(offset), Some(editor)) = (new_offset, ctx.editor()) {
            editor.move_caret_to_offset(offset);
        }
    }
}

impl RemoveCurlyBracesIntention {
    /// The context for `use_speck` if it has a path and a group with a single item.
    pub fn create_context_if_compatible(
        db: &RoverDb,
        use_speck: &PsiNode<RsUseSpeck>,
    ) -> Option<RemoveCurlyBracesIntentionContext> {
        let use_group = use_speck.use_group(db)?;
        let path = use_speck.path(db)?;
        let name = use_group.as_trivial(db)?.text(db);
        if !PsiModificationUtil::can_replace(db, &SyntaxElement::from(use_group.syntax(db))) {
            return None;
        }
        Some(RemoveCurlyBracesIntentionContext {
            path,
            use_group,
            name,
        })
    }

    /// Splices the single item of the group into the path of the use speck, keeping its alias.
    pub fn remove_curly_braces_from_use_speck(
        ctx: &mut ActionContext<'_>,
        applicable: &RemoveCurlyBracesIntentionContext,
    ) {
        let db = ctx.db;
        let RemoveCurlyBracesIntentionContext {
            path,
            use_group,
            name,
        } = applicable;
        let path = path.syntax(db);
        let use_group = use_group.syntax(db);
        let Some(use_speck) = use_group.parent() else {
            return;
        };

        // Conjure up a new use item to make a new path containing the identifier we want;
        // then attach the old path to its base.
        let factory = RsPsiFactory::new();
        let new_use_speck = factory.create_use_speck(&format!("dummy::{name}"));
        let Some(new_base_path) = new_use_speck.path().map(|path| {
            let mut base = path;
            while let Some(qualifier) = base.path() {
                base = qualifier;
            }
            base
        }) else {
            return;
        };
        let mut detached = SyntaxEditor::new(new_use_speck.syntax().clone());
        detached.replace(new_base_path.syntax().clone(), path.clone());
        let new_use_speck = match detached.finish() {
            Ok(edit) => edit.new_root.descendants().find_map(RsUseSpeck::cast),
            Err(error) => {
                tracing::error!("cannot build the new path: {error}");
                return;
            }
        };
        let Some(new_path) = new_use_speck.and_then(|speck| speck.path()) else {
            return;
        };

        // Splice the new path into the use speck and replace the group, together with the
        // `::` before it, with what follows the path in the new use speck: the alias, if any.
        let mut rest: Vec<SyntaxElement> = new_path
            .syntax()
            .siblings_with_tokens(Direction::Next)
            .skip(1)
            .collect();
        if rest
            .first()
            .is_some_and(|first| RsAlias::can_cast(first.kind()))
        {
            rest.insert(0, factory.create_whitespace(" ").into());
        }
        let group_range = RsUseSpeck::cast(use_speck.clone())
            .and_then(|speck| speck.coloncolon())
            .map_or_else(
                || SyntaxElement::from(use_group.clone()),
                SyntaxElement::from,
            )..=SyntaxElement::from(use_group.clone());

        let mut editor = SyntaxEditor::new(use_speck);
        editor.replace(path, new_path.syntax().clone());
        editor.replace_all(group_range, rest);
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot remove curly braces: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;

    fn remove_curly_braces(text: &str, speck_index: usize, caret: u32) -> (String, TextSize) {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let speck = root
            .descendants()
            .filter_map(RsUseSpeck::cast)
            .nth(speck_index)
            .unwrap();
        let speck = PsiNode::new(speck);
        let applicable = RemoveCurlyBracesIntentionContext {
            path: speck.path(&db).unwrap(),
            use_group: speck.use_group(&db).unwrap(),
            name: speck
                .use_group(&db)
                .unwrap()
                .as_trivial(&db)
                .unwrap()
                .text(&db),
        };
        let mut editor = Editor::for_file(&db, file_id).unwrap();
        editor.move_caret_to_offset(TextSize::new(caret));
        let mut ctx = ActionContext::new(&db).with_editor(&mut editor);
        RsElementBaseIntentionAction::invoke(&RemoveCurlyBracesIntention, &mut ctx, applicable);
        (editor.text().to_string(), editor.caret_offset())
    }

    #[test]
    fn removes_braces_of_a_single_item() {
        let (text, caret) = remove_curly_braces("use std::{mem};", 0, 10);
        assert_eq!(text, "use std::mem;");
        assert_eq!(caret, TextSize::new(9));
    }

    #[test]
    fn keeps_the_alias() {
        let (text, _) = remove_curly_braces("use std::{mem as m};", 0, 0);
        assert_eq!(text, "use std::mem as m;");
    }

    #[test]
    fn keeps_the_qualifier_of_the_item() {
        let (text, caret) = remove_curly_braces("use foo::{bar::baz};", 0, 19);
        assert_eq!(text, "use foo::bar::baz;");
        assert_eq!(caret, TextSize::new(17));
    }

    #[test]
    fn works_in_a_nested_group() {
        let (text, _) = remove_curly_braces("use foo::{bar::{baz}};", 1, 0);
        assert_eq!(text, "use foo::{bar::baz};");
    }
}
