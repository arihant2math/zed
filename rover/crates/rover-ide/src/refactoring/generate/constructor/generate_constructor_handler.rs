//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/constructor/GenerateConstructorHandler.kt

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{RsNamedElement, RsStructItemExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::Substitution;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsFunction, RsImplItem, RsStructItem};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::refactoring::RefactoringContext;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::refactoring::generate::{BaseGenerateAction, BaseGenerateHandler, StructMember};

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateConstructorAction;

impl BaseGenerateAction for GenerateConstructorAction {
    fn handler(&self) -> &dyn BaseGenerateHandler {
        &GenerateConstructorHandler
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GenerateConstructorHandler;

impl BaseGenerateHandler for GenerateConstructorHandler {
    fn dialog_title(&self) -> &str {
        "Select constructor parameters"
    }

    fn allow_empty_selection(&self) -> bool {
        true
    }

    fn is_impl_block_valid(&self, db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> bool {
        impl_.trait_ref(db).is_none() && is_suitable_for_constructor(db, impl_)
    }

    fn allow_empty_fields(&self) -> bool {
        true
    }

    fn perform_refactoring(
        &self,
        ctx: &mut RefactoringContext<'_>,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
    ) {
        let db = ctx.db;
        let Some(struct_name) = struct_.name(db) else {
            return;
        };
        let psi_factory = RsPsiFactory::new();
        let impl_ =
            self.get_or_create_impl_block(ctx, impl_block, &psi_factory, &struct_name, struct_);

        let Some(anchor) = impl_
            .members(db)
            .and_then(|members| members.syntax(db).last_child_or_token())
        else {
            return;
        };
        let constructor =
            self.create_constructor(db, struct_, chosen_fields, &psi_factory, substitution);
        let offset = anchor.text_range().start();

        let mut editor = SyntaxEditor::new(
            anchor
                .parent()
                .expect("the last child of the members has a parent"),
        );
        editor.insert_before(anchor, constructor.syntax().clone());
        let edit = match editor.finish() {
            Ok(edit) => edit.text_edit,
            Err(error) => {
                tracing::error!("cannot insert the constructor: {error}");
                return;
            }
        };
        let inserted_len = TextSize::of(
            &*edit
                .iter()
                .map(|indel| indel.insert.as_str())
                .collect::<String>(),
        );
        let file_id = ctx.editor.file_id();
        if ctx.transaction.add_file_edit(file_id, edit).is_err() || ctx.commit().is_err() {
            return;
        }

        let reformat = reformat_range(db, file_id, TextRange::at(offset, inserted_len));
        let mut start = offset;
        let mut end = offset + inserted_len;
        if !reformat.is_empty() {
            start = reformat.apply_to_offset(start).unwrap_or(start);
            end = reformat.apply_to_offset(end).unwrap_or(end);
            if ctx.transaction.add_file_edit(file_id, reformat).is_err() || ctx.commit().is_err() {
                return;
            }
        }
        let inserted_end = db
            .rust_syntax(file_id)
            .and_then(|root| {
                root.descendants()
                    .filter_map(RsFunction::cast)
                    .find(|function| function.syntax().text_range().start() >= start)
            })
            .map_or(end, |function| function.syntax().text_range().end());
        ctx.editor.move_caret_to_offset(inserted_end);
    }
}

impl GenerateConstructorHandler {
    fn create_constructor(
        &self,
        db: &RoverDb,
        struct_item: &PsiNode<RsStructItem>,
        selected_fields: &[StructMember],
        psi_factory: &RsPsiFactory,
        substitution: &Substitution,
    ) -> RsFunction {
        let arguments = selected_fields
            .iter()
            .map(|it| format!("{}: {}", it.argument_identifier, it.type_reference_text))
            .collect::<Vec<_>>()
            .join(",");

        let body = self.generate_body(db, struct_item, selected_fields, substitution);
        psi_factory
            .create_trait_method_member(&format!("pub fn new({arguments})->Self{{\n{body}}}\n"))
    }

    fn generate_body(
        &self,
        db: &RoverDb,
        struct_item: &PsiNode<RsStructItem>,
        selected_fields: &[StructMember],
        substitution: &Substitution,
    ) -> String {
        let (prefix, postfix) = if struct_item.is_tuple_struct(db) {
            ("(", ")")
        } else {
            ("{", "}")
        };
        let arguments = StructMember::from_struct(db, struct_item, substitution)
            .iter()
            .map(|it| {
                if selected_fields.contains(it) {
                    it.argument_identifier.as_str()
                } else {
                    it.field_identifier.as_str()
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        format!("Self{prefix}{arguments}{postfix}")
    }
}

fn is_suitable_for_constructor(db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> bool {
    impl_.trait_ref(db).is_none()
        && !impl_.members(db).is_some_and(|members| {
            members
                .children_of_type::<PsiNode<RsFunction>>(db)
                .iter()
                .any(|function| function.name(db).as_deref() == Some("new"))
        })
}

fn reformat_range(db: &RoverDb, file_id: FileId, range: TextRange) -> TextEdit {
    let (Some(root), Some(text)) = (db.rust_syntax(file_id), db.file_text(file_id)) else {
        return TextEdit::default();
    };
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    format_ranges(&*model, &text, &[range], settings.common_settings())
}
