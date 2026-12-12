//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/convertStruct/RsConvertToNamedFieldsProcessor.kt

use rover_base::bundle::RsBundle;
use rover_base::cancel::check_canceled_current;
use rover_base::ids::FileId;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsFieldsOwner, RsElementExt, RsFieldsOwner, RsNamedElement, RsReferenceElementBase,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsExpr, RsPat, RsPatStruct, RsPatTupleStruct, RsStructItem, RsStructLiteral,
    RsTupleFieldDecl,
};
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::add_remaining_arms_fix::{add_reformat_edit, inserted_ranges};

/// A usage of the converted struct or of one of its fields. `field_name` is the new name of the
/// field for field usages, and `None` for usages of the struct itself.
pub struct RsConvertToNamedFieldsUsageInfo {
    pub reference: Box<dyn RsReference>,
    pub field_name: Option<String>,
}

pub struct RsConvertToNamedFieldsProcessor {
    pub element: AnyRsFieldsOwner,
    convert_usages: bool,
    types: Vec<PsiNode<RsTupleFieldDecl>>,
    new_names: Vec<String>,
}

impl RsConvertToNamedFieldsProcessor {
    /// Names the fields `_0`, `_1`, and so on. Returns `None` if `element` has no tuple fields.
    pub fn new(
        db: &RoverDb,
        element: AnyRsFieldsOwner,
        convert_usages: bool,
    ) -> Option<RsConvertToNamedFieldsProcessor> {
        let types = RsFieldsOwner::tuple_fields(&element, db)?.tuple_field_decl_list(db);
        let new_names = (0..=types.len()).map(|it| format!("_{it}")).collect();
        Some(RsConvertToNamedFieldsProcessor {
            element,
            convert_usages,
            types,
            new_names,
        })
    }

    pub fn with_new_names(
        db: &RoverDb,
        element: AnyRsFieldsOwner,
        convert_usages: bool,
        new_names: Vec<String>,
    ) -> Option<RsConvertToNamedFieldsProcessor> {
        let mut processor = RsConvertToNamedFieldsProcessor::new(db, element, convert_usages)?;
        processor.new_names = new_names;
        Some(processor)
    }

    pub fn find_usages(&self, db: &RoverDb) -> Vec<RsConvertToNamedFieldsUsageInfo> {
        if !self.convert_usages {
            return Vec::new();
        }
        let mut usages: Vec<_> = self
            .element
            .search_references_with_self(db)
            .into_iter()
            .map(|reference| RsConvertToNamedFieldsUsageInfo {
                reference,
                field_name: None,
            })
            .collect();

        for (field, name) in self.types.iter().zip(&self.new_names) {
            check_canceled_current();
            usages.extend(
                field
                    .search_references(db, None)
                    .into_iter()
                    .map(|reference| RsConvertToNamedFieldsUsageInfo {
                        reference,
                        field_name: Some(name.clone()),
                    }),
            );
        }
        usages
    }

    pub fn perform_refactoring(
        &self,
        db: &RoverDb,
        usages: &[RsConvertToNamedFieldsUsageInfo],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        let factory = RsPsiFactory::new();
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
                Some(
                    SyntaxKind::DOT_EXPR | SyntaxKind::STRUCT_LITERAL_BODY | SyntaxKind::PAT_FIELD,
                ) => {
                    let Some(field_name) = &usage.field_name else {
                        continue;
                    };
                    let Some(name_element) = element.psi().reference_name_element(db) else {
                        continue;
                    };
                    editor.replace(name_element, factory.create_identifier(field_name));
                }
                Some(SyntaxKind::PAT_TUPLE_STRUCT) => {
                    let Some(pattern) = RsPatTupleStruct::cast(parent.clone())
                        .and_then(|pattern| self.struct_pattern(&factory, &pattern))
                    else {
                        continue;
                    };
                    editor.replace(parent, pattern.syntax().clone());
                }
                _ => {
                    let Some((call, literal)) = self.constructor_literal(&factory, &node, &parent)
                    else {
                        continue;
                    };
                    editor.replace(call.syntax().clone(), literal.syntax().clone());
                }
            }
        }

        let element_node = self.element.syntax(db);
        if let Some(editor) = editor_for(&mut editors, &element_node) {
            self.convert_fields(db, &factory, &element_node, editor);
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

    /// The `let` pattern `S { _0: a, _1: b }` equivalent to the tuple struct pattern `S(a, b)`.
    fn struct_pattern(
        &self,
        factory: &RsPsiFactory,
        pattern: &RsPatTupleStruct,
    ) -> Option<RsPatStruct> {
        let pats: Vec<RsPat> = pattern.pat_list().collect();
        let mut rest_indices = pats
            .iter()
            .enumerate()
            .filter(|(_, pat)| matches!(pat, RsPat::PatRest(_)))
            .map(|(index, _)| index);
        let first_rest = rest_indices.next();
        let last_rest = rest_indices.next_back().or(first_rest);

        let mut fields = Vec::with_capacity(pats.len());
        for (index, pat) in pats.iter().enumerate() {
            if Some(index) == first_rest {
                continue;
            }
            let field_number = match (first_rest, last_rest) {
                (Some(first), _) if index < first => index,
                (Some(_), Some(last)) if index > last => {
                    (index + self.types.len()).checked_sub(pats.len())?
                }
                (None, _) => index,
                _ => {
                    tracing::error!("unexpected `..` pattern in a tuple struct pattern");
                    return None;
                }
            };
            fields.push(format!(
                "{}:{}",
                self.new_names.get(field_number)?,
                pat.syntax().text()
            ));
        }
        if last_rest.is_some() {
            fields.push("..".to_owned());
        }

        let text = format!(
            "let {}{{{}}} = 0;",
            pattern.path()?.syntax().text(),
            fields.join(", ")
        );
        factory
            .create_statement(&text)
            .syntax()
            .descendants()
            .skip(1)
            .find_map(RsPatStruct::cast)
    }

    /// The struct literal replacing the constructor call whose callee is `path`, a child of
    /// `parent`.
    fn constructor_literal(
        &self,
        factory: &RsPsiFactory,
        path: &SyntaxNode,
        parent: &SyntaxNode,
    ) -> Option<(RsCallExpr, RsStructLiteral)> {
        let mut call = None;
        for ancestor in parent.ancestors() {
            if let Some(it) = RsCallExpr::cast(ancestor.clone()) {
                call = Some(it);
                break;
            }
            if ancestor.kind() == SyntaxKind::VALUE_ARGUMENT_LIST.raw() {
                break;
            }
        }
        let call = call?;

        let callee = call.expr()?;
        let RsExpr::PathExpr(path_expr) = &callee else {
            return None;
        };
        if path_expr.path()?.syntax() != path {
            return None;
        }

        let fields = call
            .value_argument_list()?
            .expr_list()
            .zip(&self.new_names)
            .map(|(expr, name)| format!("{name}:{}", expr.syntax().text()))
            .collect::<Vec<_>>()
            .join(",\n");
        let text = format!("let a = {}{{{fields}}};", callee.syntax().text());
        let literal = factory
            .create_statement(&text)
            .syntax()
            .descendants()
            .skip(1)
            .find_map(RsStructLiteral::cast)?;
        Some((call, literal))
    }

    /// Replaces the tuple fields of the struct with named fields.
    fn convert_fields(
        &self,
        db: &RoverDb,
        factory: &RsPsiFactory,
        element: &SyntaxNode,
        editor: &mut SyntaxEditor,
    ) -> Option<()> {
        let is_struct = matches!(self.element, AnyRsFieldsOwner::StructItem(_));
        let separator = if is_struct { ",\n" } else { ", " };
        let end = if is_struct && !self.types.is_empty() {
            ",\n}"
        } else {
            "}"
        };

        let mut fields = Vec::with_capacity(self.types.len());
        for (field, name) in self.types.iter().zip(&self.new_names) {
            let field = field.syntax(db);
            let type_reference = RsTupleFieldDecl::cast(field.clone())?.type_reference()?;
            let type_reference = type_reference.syntax();
            let prefix_len = type_reference.text_range().start() - field.text_range().start();
            let text = field.text();
            fields.push(format!(
                "{}{name}: {}",
                &text[..usize::from(prefix_len)],
                type_reference.text()
            ));
        }
        let fields = format!("{{{}{end}", fields.join(separator));
        let new_struct = factory.create_struct(&format!("struct A{fields}"));

        let tuple_fields = RsFieldsOwner::tuple_fields(&self.element, db)?.syntax(db);
        let block_fields = new_struct.block_fields()?.syntax().clone();
        let struct_item = RsStructItem::cast(element.clone());
        match struct_item.as_ref().and_then(RsStructItem::where_clause) {
            None => editor.replace(tuple_fields, block_fields),
            Some(where_clause) => {
                let where_clause = where_clause.syntax().clone();
                if let Some(whitespace) = where_clause
                    .next_sibling_or_token()
                    .filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
                {
                    editor.delete(whitespace);
                }
                let mut inserted = vec![block_fields.into()];
                if where_clause.text().contains('\n') {
                    inserted.insert(0, factory.create_newline().into());
                }
                editor.insert_all_after(where_clause, inserted);
                editor.delete(tuple_fields);
            }
        }
        if let Some(semicolon) = struct_item.and_then(|it| it.semicolon()) {
            editor.delete(semicolon);
        }
        Some(())
    }

    pub fn get_command_name(&self, db: &RoverDb) -> String {
        RsBundle::message(
            "command.name.converting.to.named.fields",
            &[&self.element.name(db).unwrap_or_default().as_str()],
        )
    }

    pub fn get_refactoring_id(&self) -> &'static str {
        "refactoring.convertToNamedFields"
    }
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
        let processor = RsConvertToNamedFieldsProcessor::new(&db, element, false).unwrap();
        let mut transaction = PsiTransaction::new();
        processor
            .perform_refactoring(&db, &[], &mut transaction)
            .unwrap();
        let edit = transaction.into_workspace_edit();
        edit.text_edit(file_id).unwrap().apply(text)
    }

    #[test]
    fn converts_struct_fields() {
        assert_eq!(
            convert("struct S(pub u32, i32);"),
            "struct S {\n    pub _0: u32,\n    _1: i32,\n}"
        );
    }

    #[test]
    fn converts_struct_with_where_clause() {
        assert_eq!(
            convert("struct S<T>(T) where T: Copy ;"),
            "struct S<T> where T: Copy {\n    _0: T,\n}"
        );
    }
}
