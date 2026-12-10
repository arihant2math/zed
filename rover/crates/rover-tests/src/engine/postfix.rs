//! Postfix templates, the way `PostfixLiveTemplate` drives them: the template key before the
//! caret, the applicability check on a copy of the file without the key and the expansion of
//! the key by Tab.

use std::sync::Arc;

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_db::RoverDb;
use rover_db::edit::Document;
use rover_ide::framework::{ActionContext, Editor, find_element_at};
use rover_ide::template::postfix::{
    PostfixTemplate, PostfixTemplateProvider, RsPostfixTemplateProvider,
};
use rover_syntax::red::SyntaxNode;
use rover_syntax::text_edit::TextEdit;
use rover_test_harness::hooks::{HookError, HookResult};

use super::postfix_storage::available_templates;

fn failed(message: impl std::fmt::Display) -> HookError {
    HookError::Failed(message.to_string())
}

/// The postfix template providers of Rust, `LanguagePostfixTemplate.LANG_EP.allForLanguage`.
pub(super) fn providers() -> Vec<Arc<dyn PostfixTemplateProvider>> {
    vec![Arc::new(RsPostfixTemplateProvider::new())]
}

/// The simple name of the class of a built-in template, from its id `<type path>#<key>`.
fn class_name(template: &dyn PostfixTemplate) -> String {
    let id = template.id();
    let type_path = id.split_once('#').map_or(id.as_str(), |(path, _)| path);
    let type_path = type_path.split('<').next().unwrap_or(type_path);
    type_path
        .rsplit("::")
        .next()
        .unwrap_or(type_path)
        .to_owned()
}

/// `Character.isJavaIdentifierPart`.
fn is_java_identifier_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// `PostfixLiveTemplate.computeTemplateKeyWithoutContextChecking`: the identifier before
/// `offset` with the terminal symbol of the provider preceding it.
fn template_key<'t>(
    provider: &dyn PostfixTemplateProvider,
    text: &'t str,
    offset: usize,
) -> Option<&'t str> {
    let prefix = text.get(..offset)?;
    let mut start = offset;
    for (index, c) in prefix.char_indices().rev() {
        start = index;
        if !is_java_identifier_part(c) {
            if !provider.is_terminal_symbol(c) {
                return None;
            }
            break;
        }
    }
    Some(&text[start..offset])
}

/// `PostfixLiveTemplate.positiveOffset`.
fn positive_offset(offset: TextSize) -> TextSize {
    if offset > TextSize::new(0) {
        offset - TextSize::new(1)
    } else {
        offset
    }
}

/// `CustomTemplateCallback.getContext`: the element at `offset` of the file `root`, as the
/// node holding the leaf there.
fn context_at(root: &SyntaxNode, offset: TextSize) -> PsiNode<RsNode> {
    let node = find_element_at(root, offset)
        .and_then(|token| token.parent())
        .unwrap_or_else(|| root.clone());
    PsiNode::new(RsNode::from(node))
}

fn rs_file(db: &RoverDb, editor: &Editor) -> HookResult<RsFile> {
    RsFile::from_file_id(db, editor.file_id()).ok_or_else(|| failed("not a Rust file"))
}

/// `createIsApplicationTemplateFunction(provider, key, file, editor).value(template)`: whether
/// `template` applies to a copy of the file with `key` before the caret removed.
fn is_applicable_template(
    db: &RoverDb,
    editor: &Editor,
    provider: &dyn PostfixTemplateProvider,
    key: &str,
    template: &dyn PostfixTemplate,
) -> HookResult<bool> {
    let current_offset = editor.caret_offset();
    let Some(new_offset) = current_offset.checked_sub(TextSize::of(key)) else {
        return Ok(false);
    };
    let file = rs_file(db, editor)?;
    let copy = file
        .copy_with_edit(
            db,
            TextEdit::delete(TextRange::new(new_offset, current_offset)),
        )
        .ok_or_else(|| failed("cannot copy the file"))?;
    let copy = provider.pre_check(db, RsFileBase::File(copy), editor, new_offset);
    let copy_root = copy.syntax(db);
    let copy_document = Document::new(editor.file_id(), copy_root.text().to_string());
    let context = context_at(&copy_root, positive_offset(new_offset));
    Ok(template.is_applicable(db, &context, &copy_document, new_offset))
}

/// `PostfixLiveTemplate.findApplicableTemplate`: the first template of `provider` with `key`
/// applicable at the caret.
fn find_applicable_template(
    db: &RoverDb,
    editor: &Editor,
    provider: &dyn PostfixTemplateProvider,
    key: &str,
) -> HookResult<Option<Arc<dyn PostfixTemplate>>> {
    for template in available_templates(db, provider) {
        if template.key() == key && is_applicable_template(db, editor, provider, key, &*template)? {
            return Ok(Some(template));
        }
    }
    Ok(None)
}

/// `PostfixLiveTemplate.isApplicableTemplate(provider, template.key, file, editor)` for the
/// template of class `template_class`, the one named `template_name` if given.
pub fn is_template_applicable(
    db: &RoverDb,
    editor: &Editor,
    template_class: &str,
    template_name: Option<&str>,
) -> HookResult<bool> {
    for provider in providers() {
        let template = provider.templates().iter().find(|template| {
            class_name(&***template) == template_class
                && template_name.is_none_or(|name| name == template.presentable_name())
        });
        if let Some(template) = template {
            let key = template.key();
            return Ok(find_applicable_template(db, editor, &*provider, &key)?.is_some());
        }
    }
    Err(HookError::Unsupported(format!(
        "no postfix template `{template_class}`{}",
        template_name.map_or_else(String::new, |name| format!(" named `{name}`"))
    )))
}

/// `PostfixLiveTemplate.isApplicableTemplate(RsPostfixTemplateProvider(), key, file, editor)`.
pub fn is_custom_template_applicable(db: &RoverDb, editor: &Editor, key: &str) -> HookResult<bool> {
    let provider = RsPostfixTemplateProvider::new();
    Ok(find_applicable_template(db, editor, &provider, key)?.is_some())
}

/// `PostfixLiveTemplate.computeTemplateKey`: the key before the caret of the first provider
/// having a template with that key applicable at the caret.
pub fn template_key_at_caret(db: &RoverDb, editor: &Editor) -> HookResult<Option<String>> {
    let offset = usize::from(editor.caret_offset());
    for provider in providers() {
        let Some(key) = template_key(&*provider, editor.text(), offset) else {
            continue;
        };
        if find_applicable_template(db, editor, &*provider, key)?.is_some() {
            return Ok(Some(key.to_owned()));
        }
    }
    Ok(None)
}

/// `PostfixLiveTemplate.computeTemplateKey` and `expand` as run by `TemplateManagerImpl` on
/// Tab: deletes the key of the first applicable template before the caret and expands the
/// template. Returns whether a template was expanded.
pub fn expand_by_tab(db: &RoverDb, editor: &mut Editor) -> HookResult<bool> {
    let offset = usize::from(editor.caret_offset());
    for provider in providers() {
        let Some(key) = template_key(&*provider, editor.text(), offset).map(str::to_owned) else {
            continue;
        };
        let Some(template) = find_applicable_template(db, editor, &*provider, &key)? else {
            continue;
        };
        expand_template(db, editor, &*provider, &key, &*template)?;
        return Ok(true);
    }
    Ok(false)
}

/// `PostfixLiveTemplate.expandTemplate`.
fn expand_template(
    db: &RoverDb,
    editor: &mut Editor,
    provider: &dyn PostfixTemplateProvider,
    key: &str,
    template: &dyn PostfixTemplate,
) -> HookResult<()> {
    let current_offset = editor.caret_offset();
    let new_offset = current_offset - TextSize::of(key);
    editor
        .delete_string(TextRange::new(new_offset, current_offset))
        .map_err(|error| failed(format!("cannot delete the template key: {error}")))?;
    editor.move_caret_to_offset(new_offset);
    editor
        .commit(db)
        .map_err(|error| failed(format!("cannot commit the editor: {error}")))?;
    let file = RsFileBase::File(rs_file(db, editor)?);
    provider.pre_expand(db, &file, editor);
    let context = context_at(&file.syntax(db), positive_offset(new_offset));
    let mut ctx = ActionContext::new(db).with_editor(editor);
    template.expand(&mut ctx, &context);
    let committed = ctx
        .commit()
        .map_err(|error| failed(format!("cannot expand the postfix template: {error}")));
    let file = RsFileBase::File(rs_file(db, editor)?);
    provider.after_expand(db, &file, editor);
    committed
}
