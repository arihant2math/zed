//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/StructFieldsExpander.kt

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiNode, RsElement};
use rover_core::psi::ext::{
    AnyRsFieldDecl, AnyRsFieldsOwner, PsiElementSyntaxElementExt, RsElementExt, RsFieldsOwnerExt,
    RsNamedElement, RsPatFieldExt, RsReferenceElement, RsTupleFieldDeclExt,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::KnownItemsRsElementExt;
use rover_core::resolve::ref_::RsPathReferenceImplExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsPat, RsPatBinding, RsPatField, RsPatRest, RsPatStruct, RsPatTupleStruct, RsPath,
    RsStructLiteral,
};
use rover_syntax::literal::{escape_identifier_if_needed, unescape_identifier};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::annotator::rs_expression_annotator::calculate_missing_fields;
use crate::fixes::add_remaining_arms_fix::{apply_and_reformat, commit_syntax_edit, reformat_ranges};
use crate::framework::action::ActionContext;
use crate::utils::rs_default_value_builder::RsDefaultValueBuilder;
use crate::utils::template::EditorExtExt;

/// Adds the fields missing in `struct_literal` with default values (built recursively for
/// nested structs if `recursive`), then lets the user edit the values with a template if the
/// action runs in an editor.
pub fn add_missing_fields_to_struct_literal(
    ctx: &mut ActionContext<'_>,
    factory: &RsPsiFactory,
    struct_literal: &PsiNode<RsStructLiteral>,
    recursive: bool,
) {
    let db = ctx.db;
    let literal = struct_literal.syntax_node(db);
    let Some(declaration) = resolve_fields_owner(db, literal.path()) else {
        return;
    };
    let Some(body) = literal.struct_literal_body() else {
        return;
    };
    let body_psi = PsiNode::new(body.clone());
    let fields_to_add = calculate_missing_fields(db, &body_psi, &declaration);
    let Some(containing_mod) = body_psi.containing_mod(db) else {
        return;
    };
    let default_value_builder = RsDefaultValueBuilder::new(
        db,
        declaration.known_items(db),
        containing_mod,
        *factory,
        recursive,
    );
    let mut editor = SyntaxEditor::new(literal.syntax().clone());
    let added_fields = default_value_builder.fill_struct(
        &mut editor,
        &body,
        &declaration.fields(db),
        &fields_to_add,
        &struct_literal.get_local_variable_visible_bindings(db),
    );
    let added_names: FxHashSet<SmolStr> = added_fields
        .iter()
        .filter_map(|field| {
            let name = field.identifier().or_else(|| field.integer_literal())?;
            Some(SmolStr::new(unescape_identifier(name.text())))
        })
        .collect();

    let Some(file_id) = literal.syntax().file_id() else {
        return;
    };
    let start = literal.syntax().text_range().start();
    if let Err(error) = apply_and_reformat(ctx, editor) {
        tracing::error!("cannot add the missing fields: {error}");
        return;
    }
    if ctx.editor.is_none() {
        return;
    }
    let Some(body) = node_at::<RsStructLiteral>(db, file_id, start)
        .and_then(|literal| literal.struct_literal_body())
    else {
        return;
    };
    let exprs: Vec<_> = body
        .struct_literal_field_list()
        .filter(|field| {
            field
                .identifier()
                .or_else(|| field.integer_literal())
                .is_some_and(|name| added_names.contains(unescape_identifier(name.text())))
        })
        .filter_map(|field| field.expr())
        .map(PsiNode::new)
        .collect();
    if let Some(editor) = ctx.editor() {
        editor.build_and_run_template(db, &PsiNode::new(body), exprs, None);
    }
}

/// Replaces `..` in a struct pattern with the missing fields, keeping the order of the
/// declaration where possible.
pub fn expand_struct_fields(
    ctx: &mut ActionContext<'_>,
    factory: &RsPsiFactory,
    pat_struct: &PsiNode<RsPatStruct>,
) {
    let db = ctx.db;
    let pat = pat_struct.syntax_node(db);
    let Some(declaration) = resolve_fields_owner(db, pat.path()) else {
        return;
    };
    let declared_names = declaration
        .fields(db)
        .iter()
        .filter_map(|field| field_name(db, field))
        .collect();
    expand_struct_fields_with(ctx, factory, &pat, declared_names);
}

fn expand_struct_fields_with(
    ctx: &mut ActionContext<'_>,
    factory: &RsPsiFactory,
    pat: &RsPatStruct,
    declared_names: Vec<SmolStr>,
) {
    let db = ctx.db;
    let Some(rbrace) = pat.rbrace() else {
        return;
    };
    let has_trailing_comma = has_comma_before(rbrace);
    let mut pat = pat.clone();
    let mut editor = SyntaxEditor::new(pat.syntax().clone());
    if let Some(pat_rest) = pat.pat_rest() {
        delete_pat_rest(&mut editor, &pat_rest);
        // `..` goes first on its own, which moves the caret out of it
        if let Some(file_id) = pat.syntax().file_id() {
            let start = pat.syntax().text_range().start();
            if let Err(error) = ctx.add_syntax_edit(editor).and_then(|()| ctx.commit()) {
                tracing::error!("cannot expand the fields of the pattern: {error}");
                return;
            }
            let Some(new_pat) = node_at::<RsPatStruct>(db, file_id, start) else {
                return;
            };
            pat = new_pat;
            editor = SyntaxEditor::new(pat.syntax().clone());
        }
    }

    let existing_fields: Vec<(RsPatField, SmolStr)> = pat
        .pat_field_list()
        .map(|field| {
            let name = PsiNode::new(field.clone())
                .pat_field_kind(db)
                .field_name(db);
            (field, name)
        })
        .collect();
    let body_field_names: FxHashSet<&SmolStr> =
        existing_fields.iter().map(|(_, name)| name).collect();
    let missing_fields: Vec<(SmolStr, RsPatField)> = declared_names
        .iter()
        .filter(|name| !body_field_names.contains(name))
        .map(|name| {
            let field = factory.create_pat_field(&escape_identifier_if_needed(name));
            (name.clone(), field)
        })
        .collect();

    let pat_element = RsPat::PatStruct(pat.clone());
    let element = |field: &RsPatField| SyntaxElement::Node(field.syntax().clone());
    let mut remaining_fields: &[(SmolStr, RsPatField)] = &missing_fields;
    if !existing_fields.is_empty() {
        let field_positions: FxHashMap<&SmolStr, usize> = declared_names
            .iter()
            .enumerate()
            .map(|(index, name)| (name, index))
            .collect();
        let mut inserted_fields_amount = 0;
        for (name, missing_field) in &missing_fields {
            let missing_field_position = field_positions[name];
            let position_before = existing_fields.iter().find(|(_, existing_name)| {
                field_positions
                    .get(existing_name)
                    .is_some_and(|&position| missing_field_position < position)
            });
            if let Some((existing_field, _)) = position_before {
                editor.insert_all_before(
                    existing_field.syntax().clone(),
                    vec![
                        element(missing_field),
                        SyntaxElement::Token(factory.create_comma()),
                    ],
                );
                inserted_fields_amount += 1;
            }
        }
        remaining_fields = &missing_fields[inserted_fields_amount..];
    }
    let fields: Vec<SyntaxElement> = remaining_fields
        .iter()
        .map(|(_, field)| element(field))
        .collect();
    add_fields_to_pat(
        &mut editor,
        factory,
        &pat_element,
        &fields,
        has_trailing_comma,
        true,
    );
    if let Err(error) = apply_and_reformat(ctx, editor) {
        tracing::error!("cannot expand the fields of the pattern: {error}");
    }
}

/// Replaces `..` in a tuple struct pattern with `_0`, `_1`, ... bindings for the missing
/// fields, then lets the user rename them with a template if the action runs in an editor.
pub fn expand_tuple_struct_fields(
    ctx: &mut ActionContext<'_>,
    factory: &RsPsiFactory,
    pat_tuple: &PsiNode<RsPatTupleStruct>,
) {
    let db = ctx.db;
    let pat = pat_tuple.syntax_node(db);
    let Some(declaration) = resolve_fields_owner(db, pat.path()) else {
        return;
    };
    let fields_count = declaration.fields(db).len();
    expand_tuple_struct_fields_with(ctx, factory, &pat, fields_count);
}

fn expand_tuple_struct_fields_with(
    ctx: &mut ActionContext<'_>,
    factory: &RsPsiFactory,
    pat: &RsPatTupleStruct,
    fields_count: usize,
) {
    let db = ctx.db;
    let Some(rparen) = pat.rparen() else {
        return;
    };
    let has_trailing_comma = has_comma_before(rparen);
    let body_fields = pat
        .pat_list()
        .filter(|pat| matches!(pat, RsPat::PatIdent(_)))
        .count();
    let missing_fields_amount = fields_count.saturating_sub(body_fields);
    let missing_fields = create_tuple_struct_missing_fields(factory, missing_fields_amount);
    let missing_names: Vec<String> = (0..missing_fields_amount)
        .map(|index| format!("_{index}"))
        .collect();
    let fields: Vec<SyntaxElement> = missing_fields
        .iter()
        .map(|field| SyntaxElement::Node(field.syntax().clone()))
        .collect();

    let mut editor = SyntaxEditor::new(pat.syntax().clone());
    add_fields_to_pat(
        &mut editor,
        factory,
        &RsPat::PatTupleStruct(pat.clone()),
        &fields,
        has_trailing_comma,
        false,
    );
    if let Some(pat_rest) = tuple_pat_rest(pat) {
        delete_pat_rest(&mut editor, &pat_rest);
    }

    let Some(file_id) = pat.syntax().file_id() else {
        return;
    };
    let start = pat.syntax().text_range().start();
    let reformatted = commit_syntax_edit(ctx, editor).and_then(|committed| {
        let mut ranges = committed.inserted;
        let first_field_start = node_at::<RsPatTupleStruct>(db, file_id, start)
            .and_then(|pat| pat.pat_list().next())
            .map(|field| field.syntax().text_range().start());
        let inserted_end = ranges.iter().map(|range| range.end()).max();
        if let Some((start, end)) = first_field_start.zip(inserted_end)
            && start < end
        {
            ranges.push(TextRange::new(start, end));
        }
        reformat_ranges(ctx, file_id, &ranges)
    });
    if let Err(error) = reformatted {
        tracing::error!("cannot expand the fields of the pattern: {error}");
        return;
    }
    if ctx.editor.is_none() {
        return;
    }
    let Some(pat) = node_at::<RsPatTupleStruct>(db, file_id, start) else {
        return;
    };
    let mut pending: FxHashSet<&str> = missing_names.iter().map(String::as_str).collect();
    let bindings: Vec<PsiNode<RsPatBinding>> = pat
        .pat_list()
        .filter_map(|pat| match pat {
            RsPat::PatIdent(ident) => ident.pat_binding(),
            _ => None,
        })
        .filter(|binding| pending.remove(binding.syntax().text().as_str()))
        .map(PsiNode::new)
        .collect();
    if let Some(editor) = ctx.editor() {
        editor.build_and_run_template(db, &PsiNode::new(pat), bindings, None);
    }
}

fn create_tuple_struct_missing_fields(factory: &RsPsiFactory, amount: usize) -> Vec<RsPatBinding> {
    (0..amount)
        .map(|i| factory.create_pat_binding(&format!("_{i}"), false, false))
        .collect()
}

/// Inserts `fields` after the element returned by [`determine_or_create_anchor`]. A pattern
/// whose `..` is already removed by `editor` must be passed with `rest_deleted`.
fn add_fields_to_pat(
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    pat: &RsPat,
    fields: &[SyntaxElement],
    has_trailing_comma: bool,
    rest_deleted: bool,
) {
    let Some(first_anchor) = determine_or_create_anchor(editor, factory, pat, rest_deleted) else {
        return;
    };
    let rest_follows = !rest_deleted && pat_rest(pat).is_some();
    let mut anchor = first_anchor.clone();
    for (index, field) in fields.iter().enumerate() {
        editor.insert_after(anchor.clone(), field.clone());
        // Do not insert comma if we are in the middle of pattern
        // since it will cause double comma in patterns with a trailing comma.
        let is_last = index + 1 == fields.len();
        if is_last && rest_follows {
            match first_anchor.next_sibling_or_token() {
                Some(next) => anchor = next,
                None => return,
            }
        } else {
            let comma = SyntaxElement::Token(factory.create_comma());
            editor.insert_after(field.clone(), comma.clone());
            anchor = comma;
        }
    }
    let is_opening_delimiter = matches!(
        SyntaxKind::from_raw(anchor.kind()),
        Some(SyntaxKind::LBRACE | SyntaxKind::LPAREN)
    );
    if !has_trailing_comma && !is_opening_delimiter {
        editor.delete(anchor);
    }
}

/// The element after which missing fields are inserted: the one before `..` if there is
/// one, otherwise the last element of the pattern body, followed by a newly inserted comma
/// if it is not a leaf.
fn determine_or_create_anchor(
    editor: &mut SyntaxEditor,
    factory: &RsPsiFactory,
    pat: &RsPat,
    rest_deleted: bool,
) -> Option<SyntaxElement> {
    let rest = pat_rest(pat);
    if !rest_deleted && let Some(rest) = &rest {
        // Picking prev sibling of '..' as anchor allows us to fill the pattern starting from '..' position
        // instead of filling pattern starting from the end.
        return SyntaxElement::Node(rest.syntax().clone()).get_prev_non_comment_sibling();
    }
    let ignored = rest.filter(|_| rest_deleted);
    let last_element_in_body = iter_siblings(
        pat.syntax().last_child_or_token()?,
        SyntaxElement::prev_sibling_or_token,
    )
    .skip(1)
    .find(|element| {
        !is_trivia(element)
            && !ignored
                .as_ref()
                .is_some_and(|rest| element.as_node() == Some(rest.syntax()))
    })?;
    if matches!(last_element_in_body, SyntaxElement::Token(_)) {
        return Some(last_element_in_body);
    }
    let comma = SyntaxElement::Token(factory.create_comma());
    editor.insert_after(last_element_in_body, comma.clone());
    Some(comma)
}

/// Deletes `..`, merging the whitespace around it.
fn delete_pat_rest(editor: &mut SyntaxEditor, pat_rest: &RsPatRest) {
    let rest = SyntaxElement::Node(pat_rest.syntax().clone());
    let is_whitespace = |element: &Option<SyntaxElement>| {
        element
            .as_ref()
            .is_some_and(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
    };
    let next = rest.next_sibling_or_token();
    if is_whitespace(&rest.prev_sibling_or_token()) && is_whitespace(&next) {
        editor.delete(next.expect("invariant: checked to be whitespace"));
    }
    editor.delete(rest);
}

fn resolve_fields_owner(db: &RoverDb, path: Option<RsPath>) -> Option<AnyRsFieldsOwner> {
    PsiNode::new(path?)
        .reference(db)?
        .deep_resolve(db)?
        .cast::<AnyRsFieldsOwner>()
}

fn field_name(db: &RoverDb, field: &AnyRsFieldDecl) -> Option<SmolStr> {
    match field {
        AnyRsFieldDecl::NamedFieldDecl(field) => RsNamedElement::name(field, db),
        AnyRsFieldDecl::TupleFieldDecl(field) => {
            RsTupleFieldDeclExt::name(field, db).map(SmolStr::from)
        }
    }
}

fn has_comma_before(closing: SyntaxToken) -> bool {
    SyntaxElement::Token(closing)
        .get_prev_non_comment_sibling()
        .is_some_and(|element| element.kind() == SyntaxKind::COMMA.raw())
}

fn pat_rest(pat: &RsPat) -> Option<RsPatRest> {
    match pat {
        RsPat::PatStruct(pat) => pat.pat_rest(),
        RsPat::PatTupleStruct(pat) => tuple_pat_rest(pat),
        _ => pat.syntax().children().find_map(RsPatRest::cast),
    }
}

fn tuple_pat_rest(pat: &RsPatTupleStruct) -> Option<RsPatRest> {
    pat.pat_list().find_map(|pat| match pat {
        RsPat::PatRest(rest) => Some(rest),
        _ => None,
    })
}

fn is_trivia(element: &SyntaxElement) -> bool {
    SyntaxKind::from_raw(element.kind()).is_some_and(SyntaxKind::is_trivia)
}

fn iter_siblings(
    first: SyntaxElement,
    next: fn(&SyntaxElement) -> Option<SyntaxElement>,
) -> impl Iterator<Item = SyntaxElement> {
    std::iter::successors(Some(first), move |element| next(element))
}

/// The node of type `N` starting at `start` in the current tree of the file.
fn node_at<N: AstNode>(db: &RoverDb, file_id: FileId, start: TextSize) -> Option<N> {
    let token = db.rust_syntax(file_id)?.token_at_offset(start).right_biased()?;
    token
        .parent_ancestors()
        .filter(|node| node.text_range().start() == start)
        .find_map(N::cast)
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;

    fn with_file<T>(text: &str, f: impl FnOnce(&RoverDb, FileId) -> T) -> T {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        f(&db, file_id)
    }

    fn expand_struct(text: &str, declared: &[&str]) -> String {
        with_file(text, |db, file_id| {
            let pat = db
                .rust_syntax(file_id)
                .unwrap()
                .descendants()
                .find_map(RsPatStruct::cast)
                .unwrap();
            let declared = declared.iter().map(|it| SmolStr::new(*it)).collect();
            let mut ctx = ActionContext::new(db);
            expand_struct_fields_with(&mut ctx, &RsPsiFactory::new(), &pat, declared);
            db.file_text(file_id).unwrap().to_string()
        })
    }

    fn expand_tuple(text: &str, fields_count: usize) -> String {
        with_file(text, |db, file_id| {
            let pat = db
                .rust_syntax(file_id)
                .unwrap()
                .descendants()
                .find_map(RsPatTupleStruct::cast)
                .unwrap();
            let mut ctx = ActionContext::new(db);
            expand_tuple_struct_fields_with(&mut ctx, &RsPsiFactory::new(), &pat, fields_count);
            db.file_text(file_id).unwrap().to_string()
        })
    }

    const ABCD: [&str; 4] = ["a", "b", "c", "d"];

    #[test]
    fn struct_fields_are_appended() {
        assert_eq!(
            expand_struct("fn f() { let Foo { a, b, .. } = foo; }", &ABCD),
            "fn f() { let Foo { a, b, c, d } = foo; }"
        );
        assert_eq!(
            expand_struct("fn f() { let Foo { .. } = foo; }", &ABCD),
            "fn f() { let Foo { a, b, c, d } = foo; }"
        );
        assert_eq!(
            expand_struct("fn f() { let Foo { a, b, c, .. } = foo; }", &ABCD),
            "fn f() { let Foo { a, b, c, d } = foo; }"
        );
    }

    #[test]
    fn struct_fields_follow_the_declaration_order() {
        assert_eq!(
            expand_struct("fn f() { let Foo { d, c, .. } = foo; }", &ABCD),
            "fn f() { let Foo { a, b, d, c } = foo; }"
        );
        assert_eq!(
            expand_struct("fn f() { let Foo { b, .. } = foo; }", &ABCD),
            "fn f() { let Foo { a, b, c, d } = foo; }"
        );
    }

    #[test]
    fn struct_without_spaces() {
        assert_eq!(
            expand_struct("fn f() { let Foo {a,b,..} = foo; }", &["a", "b", "c"]),
            "fn f() { let Foo {a,b, c } = foo; }"
        );
    }

    #[test]
    fn struct_without_missing_fields() {
        assert_eq!(
            expand_struct("fn f() { let Foo { a, .. } = foo; }", &["a"]),
            "fn f() { let Foo { a } = foo; }"
        );
        assert_eq!(
            expand_struct("fn f() { let Foo { .. } = foo; }", &[]),
            "fn f() { let Foo { } = foo; }"
        );
    }

    #[test]
    fn tuple_fields_replace_the_rest() {
        assert_eq!(
            expand_tuple("fn f() { let Foo(a, b, ..) = foo; }", 3),
            "fn f() { let Foo(a, b, _0) = foo; }"
        );
        assert_eq!(
            expand_tuple("fn f() { let Foo(a, ..) = foo; }", 3),
            "fn f() { let Foo(a, _0, _1) = foo; }"
        );
        assert_eq!(
            expand_tuple("fn f() { let Foo(a,b,..) = foo; }", 3),
            "fn f() { let Foo(a, b, _0) = foo; }"
        );
        assert_eq!(
            expand_tuple("fn f() { let Foo(..) = foo; }", 2),
            "fn f() { let Foo(_0, _1) = foo; }"
        );
    }

    #[test]
    fn tuple_rest_in_the_middle() {
        assert_eq!(
            expand_tuple("fn f() { let Foo(a, .., c) = foo; }", 3),
            "fn f() { let Foo(a, _0, c) = foo; }"
        );
        assert_eq!(
            expand_tuple("fn f() { let Foo(a, .., c,) = foo; }", 3),
            "fn f() { let Foo(a, _0, c,) = foo; }"
        );
        assert_eq!(
            expand_tuple("fn f() { let Foo(a, .., c) = foo; }", 4),
            "fn f() { let Foo(a, _0, _1, c) = foo; }"
        );
        assert_eq!(
            expand_tuple("fn f() { let Foo(a, .., c) = foo; }", 5),
            "fn f() { let Foo(a, _0, _1, _2, c) = foo; }"
        );
    }
}
