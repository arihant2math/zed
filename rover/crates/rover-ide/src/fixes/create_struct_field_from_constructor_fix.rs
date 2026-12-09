//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/CreateStructFieldFromConstructorFix.kt

use rover_base::bundle::RsBundle;
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsReferenceElement, RsStructLiteralFieldExt, RsVisibility, RsVisible};
use rover_core::psi::psi_modification_utils::ensure_trailing_comma;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsPathReferenceImplExt;
use rover_core::types::ExtensionsRsStructLiteralFieldExt;
use rover_core::types::regions::Region;
use rover_core::types::ty::{Ty, TyKind, TypeVisitable, TypeVisitor};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBlockFields, RsStructItem, RsStructLiteralField};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_type::RS_COMMENTS;
use rustc_hash::FxHashSet;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds a field used in a struct literal to the declaration of the struct.
#[derive(Debug, Clone)]
pub struct CreateStructFieldFromConstructorFix {
    struct_: PsiNode<RsStructItem>,
    field_name: String,
    field_type: Ty,
}

impl CreateStructFieldFromConstructorFix {
    fn new(
        struct_: PsiNode<RsStructItem>,
        field_name: String,
        field_type: Ty,
    ) -> CreateStructFieldFromConstructorFix {
        CreateStructFieldFromConstructorFix {
            struct_,
            field_name,
            field_type,
        }
    }

    /// The fix for `field` if its type can be written down and it belongs to a literal of a
    /// named struct with block fields or without fields.
    pub fn try_create(
        db: &RoverDb,
        field: &PsiNode<RsStructLiteralField>,
    ) -> Option<CreateStructFieldFromConstructorFix> {
        let field_name = field.syntax_node(db).identifier()?.text().to_owned();
        let field_type = field.type_(db);
        if !CreateStructFieldFromConstructorFix::can_use(&field_type) {
            return None;
        }
        let struct_ = CreateStructFieldFromConstructorFix::resolve_to_struct_item(db, field)?;
        if struct_.tuple_fields(db).is_some() {
            return None;
        }
        let struct_syntax = struct_.syntax_node(db);
        let has_unclosed_block = struct_syntax
            .block_fields()
            .is_some_and(|block_fields| block_fields.rbrace().is_none());
        if has_unclosed_block || struct_syntax.identifier().is_none() {
            return None;
        }
        Some(CreateStructFieldFromConstructorFix::new(
            struct_, field_name, field_type,
        ))
    }

    /// `{ name: type }`, the field public if `pub_`.
    fn create_block_fields(
        &self,
        db: &RoverDb,
        psi_factory: &RsPsiFactory,
        pub_: bool,
        name: &str,
        type_: &Ty,
    ) -> RsBlockFields {
        let type_text = type_.render_insertion_safe(
            db,
            None,
            usize::MAX,
            &FxHashSet::default(),
            true,
            true,
            true,
            true,
        );
        let pub_text = if pub_ { "pub " } else { " " };
        parse_block_fields(
            db,
            psi_factory,
            &format!("struct S {{ {pub_text}{name}: {type_text} }}"),
        )
    }

    /// The struct the literal `field` belongs to is a literal of.
    fn resolve_to_struct_item(
        db: &RoverDb,
        field: &PsiNode<RsStructLiteralField>,
    ) -> Option<PsiNode<RsStructItem>> {
        field
            .parent_struct_literal(db)
            .path(db)?
            .reference(db)?
            .deep_resolve(db)?
            .cast()
    }

    /// Whether `ty` contains no unknown, inferred, anonymous, projection or type parameter
    /// types and no lifetimes other than `'static`.
    fn can_use(ty: &Ty) -> bool {
        struct Visitor;

        impl TypeVisitor for Visitor {
            fn visit_ty(&mut self, ty: &Ty) -> bool {
                match ty.kind() {
                    TyKind::Unknown
                    | TyKind::TypeParameter(_)
                    | TyKind::Anon(_)
                    | TyKind::Infer(_)
                    | TyKind::Projection(_) => true,
                    _ => ty.super_visit_with(self),
                }
            }

            fn visit_region(&mut self, region: &Region) -> bool {
                !region.is_static()
            }
        }

        !ty.visit_with(&mut Visitor)
    }
}

impl RsQuickFixBase for CreateStructFieldFromConstructorFix {
    type Element = PsiNode<RsStructItem>;

    fn element(&self) -> &PsiNode<RsStructItem> {
        &self.struct_
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.create.field", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsStructItem>) {
        let db = ctx.db;
        let Some(struct_) = element.try_syntax_node(db) else {
            return;
        };
        let pub_ = element.visibility(db) == RsVisibility::Public;
        let psi_factory = RsPsiFactory::new();
        let new_fields =
            self.create_block_fields(db, &psi_factory, pub_, &self.field_name, &self.field_type);
        let Some(new_field) = new_fields.named_field_decl_list().next() else {
            return;
        };
        let indent = line_indent(struct_.syntax());
        let mut editor = SyntaxEditor::new(struct_.syntax().clone());
        match struct_.block_fields() {
            Some(block_fields) => {
                let Some(rbrace) = block_fields.rbrace() else {
                    return;
                };
                let fields: Vec<_> = block_fields.named_field_decl_list().collect();
                match fields.last() {
                    Some(last) => {
                        let separator = match last.syntax().prev_sibling_or_token() {
                            Some(SyntaxElement::Token(whitespace))
                                if whitespace.kind() == SyntaxKind::WHITE_SPACE.raw()
                                    && whitespace.text().contains('\n') =>
                            {
                                whitespace.text().to_owned()
                            }
                            _ => " ".to_owned(),
                        };
                        let psi_fields: Vec<_> = fields.iter().cloned().map(PsiNode::new).collect();
                        ensure_trailing_comma(db, &mut editor, &psi_fields);
                        let anchor = trailing_comma(last.syntax())
                            .map_or_else(|| last.syntax().clone().into(), SyntaxElement::from);
                        editor.insert_all_after(
                            anchor,
                            vec![
                                psi_factory.create_whitespace(&separator).into(),
                                new_field.syntax().clone().into(),
                                psi_factory.create_comma().into(),
                            ],
                        );
                    }
                    None => {
                        let only_whitespace =
                            block_fields.syntax().children_with_tokens().all(|it| {
                                [
                                    SyntaxKind::WHITE_SPACE,
                                    SyntaxKind::LBRACE,
                                    SyntaxKind::RBRACE,
                                ]
                                .iter()
                                .any(|kind| it.kind() == kind.raw())
                            });
                        if only_whitespace {
                            for child in block_fields.syntax().children_with_tokens() {
                                if child.kind() == SyntaxKind::WHITE_SPACE.raw() {
                                    editor.delete(child);
                                }
                            }
                        }
                        editor.insert_all_before(
                            rbrace,
                            vec![
                                psi_factory
                                    .create_whitespace(&format!("\n{indent}{INDENT}"))
                                    .into(),
                                new_field.syntax().clone().into(),
                                psi_factory.create_comma().into(),
                                psi_factory.create_whitespace(&format!("\n{indent}")).into(),
                            ],
                        );
                    }
                }
            }
            None => {
                let Some(identifier) = struct_.identifier() else {
                    return;
                };
                let block_fields = parse_block_fields(
                    db,
                    &psi_factory,
                    &format!(
                        "struct S {{\n{indent}{INDENT}{},\n{indent}}}",
                        new_field.syntax().text()
                    ),
                );
                match struct_.semicolon() {
                    Some(semicolon) => {
                        editor.replace_with_many(
                            semicolon,
                            vec![
                                psi_factory.create_whitespace(" ").into(),
                                block_fields.syntax().clone().into(),
                            ],
                        );
                    }
                    None => {
                        editor.insert_all_after(
                            identifier,
                            vec![
                                psi_factory.create_whitespace(" ").into(),
                                block_fields.syntax().clone().into(),
                            ],
                        );
                    }
                }
            }
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot create the field: {error}");
        }
    }
}

const INDENT: &str = "    ";

/// The block fields of the struct in `text`.
fn parse_block_fields(db: &RoverDb, psi_factory: &RsPsiFactory, text: &str) -> RsBlockFields {
    psi_factory
        .create_file(text)
        .psi_node()
        .syntax(db)
        .descendants()
        .find_map(RsBlockFields::cast)
        .unwrap_or_else(|| panic!("Failed to create block fields from text: `{text}`"))
}

/// The whitespace in front of `node` on its line.
fn line_indent(node: &SyntaxNode) -> String {
    let Some(previous) = node.first_token().and_then(|token| token.prev_token()) else {
        return String::new();
    };
    if previous.kind() != SyntaxKind::WHITE_SPACE.raw() {
        return String::new();
    }
    previous
        .text()
        .rsplit_once('\n')
        .map(|(_, indent)| indent.to_owned())
        .unwrap_or_default()
}

/// The comma following `node`, skipping whitespace and comments.
fn trailing_comma(node: &SyntaxNode) -> Option<SyntaxToken> {
    let next = std::iter::successors(
        node.next_sibling_or_token(),
        SyntaxElement::next_sibling_or_token,
    )
    .find(|it| it.kind() != SyntaxKind::WHITE_SPACE.raw() && !RS_COMMENTS.contains(it.kind()))?;
    next.into_token()
        .filter(|token| token.kind() == SyntaxKind::COMMA.raw())
}
