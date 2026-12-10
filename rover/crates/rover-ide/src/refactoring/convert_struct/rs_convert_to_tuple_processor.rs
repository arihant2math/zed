//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/convertStruct/RsConvertToTupleProcessor.kt

use rover_base::bundle::RsBundle;
use rover_base::cancel::check_canceled_current;
use rover_base::ids::FileId;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsFieldsOwner, RsElementExt, RsFieldsOwner, RsNamedElement, RsPatFieldExt, RsPatFieldKind,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsFieldLookup, RsNamedFieldDecl, RsPatStruct, RsPatTupleStruct, RsStructItem,
    RsStructLiteral,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashMap;

use crate::fixes::add_remaining_arms_fix::{add_reformat_edit, inserted_ranges};

/// A usage of the converted struct or of one of its fields. `position` is the index of the field
/// for field usages, and `None` for usages of the struct itself.
pub struct RsConvertToTupleUsageInfo {
    pub reference: Box<dyn RsReference>,
    pub position: Option<usize>,
}

pub struct RsConvertToTupleProcessor {
    pub element: AnyRsFieldsOwner,
    convert_usages: bool,
    field_decl_list: Vec<PsiNode<RsNamedFieldDecl>>,
}

impl RsConvertToTupleProcessor {
    /// Returns `None` if `element` has no named fields.
    pub fn new(
        db: &RoverDb,
        element: AnyRsFieldsOwner,
        convert_usages: bool,
    ) -> Option<RsConvertToTupleProcessor> {
        let field_decl_list = RsFieldsOwner::block_fields(&element, db)?.named_field_decl_list(db);
        Some(RsConvertToTupleProcessor {
            element,
            convert_usages,
            field_decl_list,
        })
    }

    pub fn find_usages(&self, db: &RoverDb) -> Vec<RsConvertToTupleUsageInfo> {
        if !self.convert_usages {
            return Vec::new();
        }
        let mut usages: Vec<_> = self
            .element
            .search_references_with_self(db)
            .into_iter()
            .map(|reference| RsConvertToTupleUsageInfo {
                reference,
                position: None,
            })
            .collect();

        for (index, field) in self.field_decl_list.iter().enumerate() {
            check_canceled_current();
            usages.extend(
                field
                    .search_references(db, None)
                    .into_iter()
                    // Other references are handled from the usages of the struct itself
                    .filter(|reference| {
                        reference
                            .element()
                            .syntax(db)
                            .parent()
                            .is_some_and(|parent| parent.kind() == SyntaxKind::DOT_EXPR.raw())
                    })
                    .map(|reference| RsConvertToTupleUsageInfo {
                        reference,
                        position: Some(index),
                    }),
            );
        }
        usages
    }

    pub fn perform_refactoring(
        &self,
        db: &RoverDb,
        usages: &[RsConvertToTupleUsageInfo],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        let factory = RsPsiFactory::new();
        let fields: Vec<RsNamedFieldDecl> = self
            .field_decl_list
            .iter()
            .filter_map(|field| RsNamedFieldDecl::cast(field.syntax(db)))
            .collect();
        let mut editors: Vec<(FileId, SyntaxEditor)> = Vec::new();

        for usage in usages {
            let element = usage.reference.element();
            let node = element.syntax(db);
            let Some(parent) = node.parent() else {
                continue;
            };
            let Some(editor) = editor_for(&mut editors, &node) else {
                continue;
            };
            match SyntaxKind::from_raw(parent.kind()) {
                Some(SyntaxKind::DOT_EXPR) => {
                    let Some(field_lookup) = usage
                        .position
                        .and_then(|position| field_lookup(&factory, position))
                    else {
                        continue;
                    };
                    editor.replace(node, field_lookup.syntax().clone());
                }
                Some(SyntaxKind::PAT_STRUCT) => {
                    let Some(pattern) = RsPatStruct::cast(parent.clone())
                        .and_then(|pattern| tuple_struct_pattern(db, &factory, &fields, &pattern))
                    else {
                        continue;
                    };
                    editor.replace(parent, pattern.syntax().clone());
                }
                Some(SyntaxKind::STRUCT_LITERAL) => {
                    let Some(replacement) = RsStructLiteral::cast(parent.clone())
                        .and_then(|literal| constructor(&factory, &fields, &literal))
                    else {
                        continue;
                    };
                    editor.replace(parent, replacement);
                }
                _ => {}
            }
        }

        let element_node = self.element.syntax(db);
        if let Some(editor) = editor_for(&mut editors, &element_node) {
            self.convert_fields(db, &factory, &fields, &element_node, editor);
        }

        let mut files = Vec::with_capacity(editors.len());
        for (_, editor) in editors {
            files.push(transaction.add_syntax_edit(editor)?);
        }
        let inserted: Vec<_> = files
            .into_iter()
            .filter_map(|file_id| {
                let edit = transaction.pending_text_edit(file_id)?;
                Some((file_id, inserted_ranges(edit)))
            })
            .collect();
        transaction.commit_to_db(db)?;
        for (file_id, ranges) in &inserted {
            add_reformat_edit(db, transaction, *file_id, ranges)?;
        }
        Ok(())
    }

    /// Replaces the block fields of the element with tuple fields.
    fn convert_fields(
        &self,
        db: &RoverDb,
        factory: &RsPsiFactory,
        fields: &[RsNamedFieldDecl],
        element: &SyntaxNode,
        editor: &mut SyntaxEditor,
    ) -> Option<()> {
        let mut types = Vec::with_capacity(fields.len());
        for field in fields {
            let field_node = field.syntax();
            let type_reference = field.type_reference()?;
            let identifier = field.identifier()?;
            let prefix_len = identifier.text_range().start() - field_node.text_range().start();
            let text = field_node.text();
            types.push(format!(
                "{}{}",
                &text[..usize::from(prefix_len)],
                type_reference.syntax().text()
            ));
        }
        let new_struct = factory.create_struct(&format!("struct A({});", types.join(", ")));

        let block_fields = RsFieldsOwner::block_fields(&self.element, db)?.syntax(db);
        let tuple_fields = new_struct.tuple_fields()?.syntax().clone();
        let struct_item = RsStructItem::cast(element.clone());
        let anchor = match struct_item.as_ref().and_then(RsStructItem::where_clause) {
            None => {
                editor.replace(block_fields.clone(), tuple_fields);
                SyntaxElement::from(block_fields)
            }
            Some(where_clause) => {
                let where_clause = where_clause.syntax().clone();
                let before_where = std::iter::successors(
                    where_clause.prev_sibling_or_token(),
                    SyntaxElement::prev_sibling_or_token,
                )
                .find(|it| it.kind() != SyntaxKind::WHITE_SPACE.raw())?;
                editor.insert_after(before_where, tuple_fields);

                let whitespace = block_fields
                    .prev_sibling_or_token()
                    .filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw());
                if let Some(whitespace) = &whitespace {
                    editor.delete(whitespace.clone());
                }
                editor.delete(block_fields.clone());
                if let Some(comma) = where_clause
                    .last_child_or_token()
                    .filter(|it| it.kind() == SyntaxKind::COMMA.raw())
                {
                    editor.delete(comma);
                }
                element
                    .children_with_tokens()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .find(|it| {
                        it.as_node() != Some(&block_fields) && Some(it) != whitespace.as_ref()
                    })?
            }
        };
        if struct_item.is_some() {
            editor.insert_after(anchor, factory.create_semicolon());
        }
        Some(())
    }

    pub fn get_command_name(&self, db: &RoverDb) -> String {
        RsBundle::message(
            "command.name.converting.to.tuple",
            &[&self.element.name(db).unwrap_or_default().as_str()],
        )
    }

    pub fn get_refactoring_id(&self) -> &'static str {
        "refactoring.convertToTuple"
    }
}

/// The field lookup `.position` replacing a lookup of a named field.
fn field_lookup(factory: &RsPsiFactory, position: usize) -> Option<RsFieldLookup> {
    factory
        .create_expression(&format!("a.{position}"))
        .syntax()
        .descendants()
        .find_map(RsFieldLookup::cast)
}

/// The tuple struct pattern `S(a, b)` equivalent to the struct pattern `S { a, b }`.
fn tuple_struct_pattern(
    db: &RoverDb,
    factory: &RsPsiFactory,
    fields: &[RsNamedFieldDecl],
    pattern: &RsPatStruct,
) -> Option<RsPatTupleStruct> {
    let patterns: FxHashMap<String, String> = pattern
        .pat_field_list()
        .map(|field| {
            let kind = PsiNode::new(field).pat_field_kind(db);
            let name = kind.field_name(db).to_string();
            let text = match kind {
                RsPatFieldKind::Full { pat, .. } => pat.syntax(db).text(),
                RsPatFieldKind::Shorthand { binding, .. } => binding.syntax(db).text(),
            };
            (name, text)
        })
        .collect();
    let patterns = fields
        .iter()
        .map(|field| {
            let name = field.identifier()?;
            Some(patterns.get(name.text()).map_or("_", String::as_str))
        })
        .collect::<Option<Vec<_>>>()?;
    let text = format!(
        "let {}({}) = 0;",
        pattern.path()?.syntax().text(),
        patterns.join(", ")
    );
    factory
        .create_statement(&text)
        .syntax()
        .descendants()
        .skip(1)
        .find_map(RsPatTupleStruct::cast)
}

/// The call of the tuple constructor, or the struct literal with the numbered fields if the
/// literal has a base expression, replacing `literal`.
fn constructor(
    factory: &RsPsiFactory,
    fields: &[RsNamedFieldDecl],
    literal: &RsStructLiteral,
) -> Option<SyntaxNode> {
    let path = literal.path()?.syntax().text();
    let body = literal.struct_literal_body()?;
    let literal_fields = body.struct_literal_field_list().filter_map(|field| {
        let name = field.identifier()?;
        let value = field
            .expr()
            .map_or_else(|| name.text().to_owned(), |expr| expr.syntax().text());
        Some((name, value))
    });

    if body.dotdot().is_some() {
        let base = body.expr()?.syntax().text();
        let mut values = Vec::new();
        for (name, value) in literal_fields {
            let index = fields.iter().position(|field| {
                field
                    .identifier()
                    .is_some_and(|it| it.text() == name.text())
            })?;
            values.push(format!("{index}: {value}"));
        }
        values.push(format!("..{base}"));
        let text = format!("let a = {path} {{ {} }};", values.join(", "));
        return factory
            .create_statement(&text)
            .syntax()
            .descendants()
            .skip(1)
            .find_map(RsStructLiteral::cast)
            .map(|it| it.syntax().clone());
    }

    let values: FxHashMap<String, String> = literal_fields
        .map(|(name, value)| (name.text().to_owned(), value))
        .collect();
    let values = fields
        .iter()
        .map(|field| {
            let name = field.identifier()?;
            Some(values.get(name.text()).map_or("_", String::as_str))
        })
        .collect::<Option<Vec<_>>>()?;
    let text = format!("let a = {path}({});", values.join(", "));
    factory
        .create_statement(&text)
        .syntax()
        .descendants()
        .skip(1)
        .find_map(RsCallExpr::cast)
        .map(|it| it.syntax().clone())
}

/// The editor of the file containing `node`, created on first use.
fn editor_for<'a>(
    editors: &'a mut Vec<(FileId, SyntaxEditor)>,
    node: &SyntaxNode,
) -> Option<&'a mut SyntaxEditor> {
    let file_id = node.file_id()?;
    let index = match editors.iter().position(|(id, _)| *id == file_id) {
        Some(index) => index,
        None => {
            editors.push((file_id, SyntaxEditor::new(node.root())));
            editors.len() - 1
        }
    };
    Some(&mut editors[index].1)
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::db::Change;

    use super::*;

    fn convert(text: &str) -> String {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/lib.rs");
        let mut change = Change::new();
        change.set_file_text(path.clone(), text);
        db.apply_change(change).unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let item = root.descendants().find_map(RsStructItem::cast).unwrap();
        let element = AnyRsFieldsOwner::StructItem(PsiNode::new(item));
        let processor = RsConvertToTupleProcessor::new(&db, element, false).unwrap();
        let usages = processor.find_usages(&db);
        let mut transaction = PsiTransaction::new();
        processor
            .perform_refactoring(&db, &usages, &mut transaction)
            .unwrap();
        let edit = transaction.into_workspace_edit();
        edit.text_edit(file_id).unwrap().apply(text)
    }

    #[test]
    fn converts_struct_fields() {
        assert_eq!(
            convert("struct S{pub a: u32, b:i32}"),
            "struct S(pub u32, i32);"
        );
    }

    #[test]
    fn converts_empty_struct() {
        assert_eq!(convert("struct S{}"), "struct S();");
    }

    #[test]
    fn converts_struct_with_where_clause() {
        assert_eq!(
            convert("struct S<T> where T: Copy, {a: T}"),
            "struct S<T>(T) where T: Copy;"
        );
    }

    fn rewrite_usage(text: &str) -> String {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/lib.rs");
        let mut change = Change::new();
        change.set_file_text(path.clone(), text);
        db.apply_change(change).unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let fields: Vec<_> = root
            .descendants()
            .find_map(RsStructItem::cast)
            .unwrap()
            .block_fields()
            .unwrap()
            .named_field_decl_list()
            .collect();
        let factory = RsPsiFactory::new();
        if let Some(pattern) = root.descendants().find_map(RsPatStruct::cast) {
            let pattern = tuple_struct_pattern(&db, &factory, &fields, &pattern).unwrap();
            return pattern.syntax().text();
        }
        let literal = root.descendants().find_map(RsStructLiteral::cast).unwrap();
        constructor(&factory, &fields, &literal).unwrap().text()
    }

    #[test]
    fn converts_struct_pattern() {
        assert_eq!(
            rewrite_usage(
                "struct S{a: u8, b: u8, c: u8} fn f() { let S{ref a, b: mut x, ..} = s; }"
            ),
            "S(ref a, mut x, _)"
        );
    }

    #[test]
    fn converts_struct_literal() {
        assert_eq!(
            rewrite_usage("struct S{a: u8, b: u8} fn f() { S{b: 1, a}; }"),
            "S(a, 1)"
        );
    }

    #[test]
    fn converts_struct_literal_with_base() {
        assert_eq!(
            rewrite_usage("struct S{a: u8, b: u8} fn f() { S{b: 1, ..x}; }"),
            "S { 1: 1, ..x }"
        );
    }
}
