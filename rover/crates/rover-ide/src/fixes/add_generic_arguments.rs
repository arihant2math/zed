//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddGenericArguments.kt

use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode};
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, AnyRsMethodOrPath, PsiElementSyntaxElementExt,
    RsGenericDeclarationExt, RsNamedElement,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsPath, RsTypeArgumentList, RsTypeReference};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::inspections::rs_wrong_generic_arguments_number_inspection::get_type_arguments_and_declaration;
use crate::utils::template::EditorExtExt;

/// Adds placeholders for the missing generic arguments of a path or method call and lets the
/// user edit them.
#[derive(Debug, Clone)]
pub struct AddGenericArguments {
    declaration: AnyRsGenericDeclaration,
    element: AnyRsMethodOrPath,
    arguments_name: &'static str,
}

impl AddGenericArguments {
    pub fn new(
        db: &RoverDb,
        declaration: AnyRsGenericDeclaration,
        element: AnyRsMethodOrPath,
    ) -> AddGenericArguments {
        let arguments_name = AddGenericArguments::arguments_name(db, &declaration);
        AddGenericArguments {
            declaration,
            element,
            arguments_name,
        }
    }

    /// What the missing arguments are called: type, const or generic arguments.
    fn arguments_name(db: &RoverDb, declaration: &AnyRsGenericDeclaration) -> &'static str {
        let has_type_parameters = !declaration.type_parameters(db).is_empty();
        let has_const_parameters = !declaration.const_parameters(db).is_empty();
        match (has_type_parameters, has_const_parameters) {
            (true, false) => "type arguments",
            (false, true) => "const arguments",
            _ => "generic arguments",
        }
    }
}

impl RsQuickFixBase for AddGenericArguments {
    type Element = AnyRsMethodOrPath;

    fn element(&self) -> &AnyRsMethodOrPath {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.missing.generic.arguments", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.missing", &[&self.arguments_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsMethodOrPath) {
        let Some(inserted) = insert_generic_arguments_if_needed(ctx, element) else {
            return;
        };
        let db = ctx.db;
        let Some(owner) = inserted.first().cloned() else {
            return;
        };
        if let Some(editor) = ctx.editor() {
            editor.build_and_run_template(db, &owner, inserted, None);
        }
    }
}

/// Adds placeholders named after the parameters for the missing required generic arguments of
/// `path_or_method_call` and returns the inserted arguments; `None` if none are missing.
pub fn insert_generic_arguments_if_needed(
    ctx: &mut ActionContext<'_>,
    path_or_method_call: &AnyRsMethodOrPath,
) -> Option<Vec<AnyRsElement>> {
    let db = ctx.db;
    let (type_arguments_existing, declaration) =
        get_type_arguments_and_declaration(db, path_or_method_call)?;

    let required_parameters = declaration.required_generic_parameters(db);
    if required_parameters.is_empty() {
        return None;
    }

    let factory = RsPsiFactory::new();
    let type_arguments = match type_arguments_existing {
        Some(type_arguments) => type_arguments,
        None => {
            // this can only happen for type references (base types/trait refs)
            let AnyRsMethodOrPath::Path(path) = path_or_method_call else {
                return None;
            };
            path.add_empty_type_arguments(ctx, &factory)?
        }
    };

    let list = type_arguments.syntax_node(db);
    let argument_count = list.type_reference_list().count() + list.expr_list().count();
    if argument_count >= required_parameters.len() {
        return None;
    }

    let missing_params: Vec<RsTypeReference> = required_parameters
        .iter()
        .skip(argument_count)
        .map(|it| {
            let name = it.name(db);
            factory.create_type(name.as_deref().unwrap_or("_"))
        })
        .collect();
    let last_argument = list
        .lifetime_list()
        .map(|it| it.syntax().clone())
        .chain(list.type_reference_list().map(|it| it.syntax().clone()))
        .chain(list.expr_list().map(|it| it.syntax().clone()))
        .max_by_key(|it| it.text_range().start())
        .map(SyntaxElement::Node)
        .or_else(|| list.lt().map(SyntaxElement::Token))?;
    let inserted = type_arguments.add_elements(ctx, missing_params, &last_argument, &factory);
    Some(
        inserted
            .into_iter()
            .filter_map(|it| AnyRsElement::from_psi_node(it.upcast()))
            .collect(),
    )
}

pub trait AddGenericArgumentsRsPathExt {
    /// Adds `<>` after the name of the path and returns it.
    fn add_empty_type_arguments(
        &self,
        ctx: &mut ActionContext<'_>,
        factory: &RsPsiFactory,
    ) -> Option<PsiNode<RsTypeArgumentList>>;
}

impl AddGenericArgumentsRsPathExt for PsiNode<RsPath> {
    fn add_empty_type_arguments(
        &self,
        ctx: &mut ActionContext<'_>,
        factory: &RsPsiFactory,
    ) -> Option<PsiNode<RsTypeArgumentList>> {
        let db = ctx.db;
        let identifier = self.syntax_node(db).identifier()?;
        let offset = identifier.text_range().end();
        let list = factory.create_type_argument_list(std::iter::empty::<&str>());

        let mut editor = SyntaxEditor::new(self.syntax(db));
        editor.insert_after(
            SyntaxElement::Token(identifier),
            SyntaxElement::Node(list.syntax().clone()),
        );
        let file_id = apply_edit(ctx, editor)?;

        let root = db.rust_syntax(file_id)?;
        root.descendants()
            .filter_map(RsTypeArgumentList::cast)
            .find(|it| it.syntax().text_range().start() == offset)
            .map(PsiNode::new)
    }
}

pub trait AddGenericArgumentsRsTypeArgumentListExt {
    /// Adds `elements` after `anchor`, separated by commas, and returns the inserted elements:
    /// `Foo<A>` with `[B, C]` becomes `Foo<A, B, C>`.
    fn add_elements<T: AstNode>(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: Vec<T>,
        anchor: &SyntaxElement,
        factory: &RsPsiFactory,
    ) -> Vec<PsiNode<T>>;
}

impl AddGenericArgumentsRsTypeArgumentListExt for PsiNode<RsTypeArgumentList> {
    fn add_elements<T: AstNode>(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: Vec<T>,
        anchor: &SyntaxElement,
        factory: &RsPsiFactory,
    ) -> Vec<PsiNode<T>> {
        let db = ctx.db;
        let list = self.syntax(db);
        let list_start = list.text_range().start();
        let count = elements.len();
        let nodes = elements.iter().map(|it| it.syntax().clone()).collect();
        let Some((editor, insertion_offset)) = insertion_editor(&list, nodes, anchor, factory)
        else {
            return Vec::new();
        };
        let Some(file_id) = apply_edit(ctx, editor) else {
            return Vec::new();
        };

        let Some(root) = db.rust_syntax(file_id) else {
            return Vec::new();
        };
        let Some(list) = root
            .descendants()
            .filter_map(RsTypeArgumentList::cast)
            .find(|it| it.syntax().text_range().start() == list_start)
        else {
            return Vec::new();
        };
        list.syntax()
            .children()
            .filter(|it| it.text_range().start() >= insertion_offset)
            .filter_map(T::cast)
            .take(count)
            .map(PsiNode::new)
            .collect()
    }
}

/// Inserts `elements` into `list` after `anchor`, separated by commas, and returns the editor
/// with the offset the insertion starts at.
fn insertion_editor(
    list: &SyntaxNode,
    elements: Vec<SyntaxNode>,
    anchor: &SyntaxElement,
    factory: &RsPsiFactory,
) -> Option<(SyntaxEditor, TextSize)> {
    let next_sibling = anchor.get_next_non_comment_sibling()?;
    let add_comma_after = is_comma(&next_sibling);
    let anchor = if add_comma_after {
        next_sibling
    } else {
        anchor.clone()
    };
    let insertion_offset = anchor.text_range().end();

    let mut inserted: Vec<SyntaxElement> = Vec::new();
    let mut after_separator = is_comma(&anchor);
    let mut after_lt = anchor.kind() == SyntaxKind::LT.raw();
    for element in elements {
        if !after_separator && !after_lt {
            inserted.push(factory.create_comma().into());
        }
        if !after_lt {
            inserted.push(factory.create_whitespace(" ").into());
        }
        inserted.push(element.into());
        after_separator = false;
        after_lt = false;
    }

    let mut editor = SyntaxEditor::new(list.clone());
    if add_comma_after {
        inserted.push(factory.create_comma().into());
        match anchor.next_sibling_or_token() {
            Some(whitespace) if whitespace.kind() == SyntaxKind::WHITE_SPACE.raw() => {
                if !whitespace_has_line_break(&whitespace) {
                    editor.replace(whitespace, factory.create_whitespace(" "));
                }
            }
            _ => inserted.push(factory.create_whitespace(" ").into()),
        }
    }
    editor.insert_all_after(anchor, inserted);
    Some((editor, insertion_offset))
}

/// Commits `editor` and returns the file it edited.
fn apply_edit(ctx: &mut ActionContext<'_>, editor: SyntaxEditor) -> Option<FileId> {
    let file_id = editor.root().file_id()?;
    let result = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit());
    if let Err(error) = result {
        tracing::error!("cannot add generic arguments: {error}");
        return None;
    }
    Some(file_id)
}

fn whitespace_has_line_break(element: &SyntaxElement) -> bool {
    match element {
        SyntaxElement::Token(token) => token.text().contains('\n'),
        SyntaxElement::Node(node) => node.text().to_string().contains('\n'),
    }
}

fn is_comma(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::COMMA.raw()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(text: &str, params: &[&str]) -> String {
        let factory = RsPsiFactory::new();
        let type_ = factory.create_type(text);
        let list = type_
            .syntax()
            .descendants()
            .find_map(RsTypeArgumentList::cast)
            .unwrap();
        let last_argument = list
            .lifetime_list()
            .map(|it| it.syntax().clone())
            .chain(list.type_reference_list().map(|it| it.syntax().clone()))
            .chain(list.expr_list().map(|it| it.syntax().clone()))
            .max_by_key(|it| it.text_range().start())
            .map(SyntaxElement::Node)
            .or_else(|| list.lt().map(SyntaxElement::Token))
            .unwrap();
        let elements = params
            .iter()
            .map(|it| factory.create_type(it).syntax().clone())
            .collect();
        let (editor, _) =
            insertion_editor(list.syntax(), elements, &last_argument, &factory).unwrap();
        let root_text = list.syntax().root().text().to_string();
        let edited = editor.finish_text_edit().apply(&root_text);
        let prefix_len = root_text.find(text).unwrap();
        let suffix_len = root_text.len() - prefix_len - text.len();
        edited[prefix_len..edited.len() - suffix_len].to_owned()
    }

    #[test]
    fn adds_to_empty_list() {
        assert_eq!(add("S<>", &["T"]), "S<T>");
        assert_eq!(add("S<>", &["T", "R"]), "S<T, R>");
    }

    #[test]
    fn adds_after_last_argument() {
        assert_eq!(add("S<u32>", &["R"]), "S<u32, R>");
        assert_eq!(add("S<'a, u32>", &["R", "Q"]), "S<'a, u32, R, Q>");
    }

    #[test]
    fn keeps_trailing_comma_and_following_arguments() {
        assert_eq!(add("S<u32,>", &["R"]), "S<u32, R, >");
        assert_eq!(add("S<u32, Item = u32>", &["B"]), "S<u32, B, Item = u32>");
        assert_eq!(
            add("Trait< /*A*/   u32 /*A*/,   /*Item*/ Item = u32 >", &["B"]),
            "Trait< /*A*/   u32 /*A*/, B, /*Item*/ Item = u32 >"
        );
    }
}
