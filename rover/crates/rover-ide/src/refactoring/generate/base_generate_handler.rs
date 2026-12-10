//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/BaseGenerateHandler.kt

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{AnyRsItemElement, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::*;
use rover_core::psi::rs_file::RsFileBase;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::RsCachedImplItem;
use rover_core::types::{ExtensionsRsTypeReferenceExt, Substitution};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsImplItem, RsPathType, RsStructItem};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::framework::refactoring::{
    RefactoringContext, RefactoringHandler, RefactoringUi, StructMemberChooserUi,
};
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::refactoring::generate::struct_member::StructMember;
use crate::refactoring::generate::ui::show_struct_member_chooser_dialog;

/// A "Generate" action: a [`RefactoringHandler`] delegating to a [`BaseGenerateHandler`].
pub trait BaseGenerateAction: Send + Sync {
    fn handler(&self) -> &dyn BaseGenerateHandler;

    fn is_valid_for_file(&self, db: &RoverDb, editor: &Editor, file: &RsFileBase) -> bool {
        self.handler().is_valid_for(db, editor, file)
    }
}

impl<T: BaseGenerateAction> RefactoringHandler for T {
    fn is_available_on_element_in_editor_and_file(
        &self,
        db: &RoverDb,
        _element: &SyntaxToken,
        editor: &Editor,
        file: &RsFileBase,
    ) -> bool {
        self.is_valid_for_file(db, editor, file)
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        self.handler().invoke(ctx)
    }
}

#[derive(Debug, Clone)]
pub struct Context {
    pub struct_: PsiNode<RsStructItem>,
    pub fields: Vec<StructMember>,
    pub substitution: Substitution,
    pub impl_block: Option<PsiNode<RsImplItem>>,
}

pub trait BaseGenerateHandler {
    fn allow_empty_selection(&self) -> bool {
        false
    }

    fn dialog_title(&self) -> &str;

    fn is_valid_for(&self, db: &RoverDb, editor: &Editor, file: &RsFileBase) -> bool {
        get_context(self, db, editor, file).is_some()
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        let (db, file) = (ctx.db, ctx.file.clone());
        let Some(context) = get_context(self, db, ctx.editor, &file) else {
            return;
        };
        select_members(self, ctx, &context);
    }

    fn get_or_create_impl_block(
        &self,
        ctx: &mut RefactoringContext<'_>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        psi_factory: &RsPsiFactory,
        struct_name: &str,
        struct_: &PsiNode<RsStructItem>,
    ) -> PsiNode<RsImplItem> {
        if let Some(impl_block) = impl_block {
            return impl_block.clone();
        }
        let db = ctx.db;
        if let Some(sibling) = find_sibling_impl_item(db, struct_) {
            return sibling;
        }
        let type_parameter_list = struct_.type_parameter_list(db).map(|it| it.syntax_node(db));
        let where_clause = struct_.where_clause(db).map(|it| it.syntax_node(db));
        let impl_ = psi_factory.create_inherent_impl_item(
            struct_name,
            type_parameter_list.as_ref(),
            where_clause.as_ref(),
        );
        insert_impl_after(ctx, psi_factory, struct_, impl_)
    }

    fn is_impl_block_valid(&self, db: &RoverDb, impl_: &PsiNode<RsImplItem>) -> bool {
        impl_.trait_ref(db).is_none()
    }

    fn is_struct_valid(&self, _db: &RoverDb, _struct_: &PsiNode<RsStructItem>) -> bool {
        true
    }

    fn is_field_valid(
        &self,
        _db: &RoverDb,
        _member: &StructMember,
        _impl_: Option<&PsiNode<RsImplItem>>,
    ) -> bool {
        true
    }

    fn allow_empty_fields(&self) -> bool {
        false
    }

    fn perform_refactoring(
        &self,
        ctx: &mut RefactoringContext<'_>,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
    );
}

fn get_context<H: BaseGenerateHandler + ?Sized>(
    handler: &H,
    db: &RoverDb,
    editor: &Editor,
    file: &RsFileBase,
) -> Option<Context> {
    let token = find_element_at(&file.syntax(db), editor.caret_offset())?;
    let element = PsiNode::new(RsNode::from(token.parent()?));
    let (struct_item, impl_) = match element.ancestor_or_self::<PsiNode<RsStructItem>>(db) {
        Some(struct_) => (struct_, None),
        None => {
            let Some(AnyRsItemElement::ImplItem(impl_)) =
                element.ancestor_or_self::<AnyRsItemElement>(db)
            else {
                return None;
            };
            if !handler.is_impl_block_valid(db, &impl_) {
                return None;
            }
            let struct_ = impl_
                .type_reference(db)?
                .skip_parens(db)
                .cast::<RsPathType>()?
                .path(db)?
                .reference(db)?
                .resolve(db)?
                .psi()
                .cast::<RsStructItem>()?;
            (struct_, Some(impl_))
        }
    };

    if !handler.is_struct_valid(db, &struct_item) {
        return None;
    }
    let substitution = impl_
        .as_ref()
        .and_then(|it| it.type_reference(db))
        .map(|it| it.raw_type(db).type_parameter_values(db))
        .unwrap_or_default();
    let fields: Vec<StructMember> = StructMember::from_struct(db, &struct_item, &substitution)
        .into_iter()
        .filter(|it| handler.is_field_valid(db, it, impl_.as_ref()))
        .collect();
    if fields.is_empty() && !handler.allow_empty_fields() {
        return None;
    }

    Some(Context {
        struct_: struct_item,
        fields,
        substitution,
        impl_block: impl_,
    })
}

/// Lets a [`RefactoringUi`] behind a trait object choose struct members.
struct ChooserUi<'a, 'b>(&'a mut (dyn RefactoringUi + 'b));

impl StructMemberChooserUi for ChooserUi<'_, '_> {
    fn select_members(
        &mut self,
        data: crate::framework::refactoring::MemberChooserData,
    ) -> Option<Vec<usize>> {
        StructMemberChooserUi::select_members(&mut *self.0, data)
    }
}

fn select_members<H: BaseGenerateHandler + ?Sized>(
    handler: &H,
    ctx: &mut RefactoringContext<'_>,
    context: &Context,
) {
    let Some(chosen_fields) = show_struct_member_chooser_dialog(
        ctx.db,
        &mut ChooserUi(&mut *ctx.ui),
        &context.struct_,
        &context.fields,
        handler.dialog_title(),
        handler.allow_empty_selection(),
    ) else {
        return;
    };
    handler.perform_refactoring(
        ctx,
        &context.struct_,
        context.impl_block.as_ref(),
        &chosen_fields,
        &context.substitution,
    );
}

/// Adds `impl_` after `struct_` and returns the committed impl.
fn insert_impl_after(
    ctx: &mut RefactoringContext<'_>,
    psi_factory: &RsPsiFactory,
    struct_: &PsiNode<RsStructItem>,
    impl_: RsImplItem,
) -> PsiNode<RsImplItem> {
    let db = ctx.db;
    let struct_syntax = struct_.syntax(db);
    let mut editor = SyntaxEditor::new(struct_syntax.root());
    editor.insert_all_after(
        struct_syntax.clone(),
        vec![
            psi_factory
                .create_whitespace(&format!("\n\n{}", indent_of(&struct_syntax)))
                .into(),
            SyntaxElement::from(impl_.syntax().clone()),
        ],
    );
    let result = ctx
        .transaction
        .add_syntax_edit(editor)
        .and_then(|file_id| ctx.commit().map(|()| file_id));
    let file_id = match result {
        Ok(file_id) => file_id,
        Err(error) => {
            tracing::error!("cannot create an impl block: {error}");
            return PsiNode::new(impl_);
        }
    };
    let start = struct_syntax.text_range().start();
    let Some(inserted) = find_impl_after_struct(db, file_id, start) else {
        tracing::error!("cannot find the created impl block");
        return PsiNode::new(impl_);
    };
    let reformat = reformat_range(db, file_id, inserted.syntax().text_range());
    if !reformat.is_empty() {
        let result = ctx
            .transaction
            .add_file_edit(file_id, reformat)
            .map_err(Into::into)
            .and_then(|()| ctx.commit());
        if let Err(error) = result {
            tracing::error!("cannot reformat the created impl block: {error}");
            return PsiNode::new(inserted);
        }
    }
    PsiNode::new(find_impl_after_struct(ctx.db, file_id, start).unwrap_or(inserted))
}

fn find_impl_after_struct(
    db: &RoverDb,
    file_id: FileId,
    struct_start: TextSize,
) -> Option<RsImplItem> {
    db.rust_syntax(file_id)?
        .descendants()
        .find(|node| {
            node.kind() == SyntaxKind::STRUCT_ITEM.raw()
                && node.text_range().start() == struct_start
        })
        .and_then(|node| RsImplItem::cast(node.next_sibling()?))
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

/// The whitespace between the start of the line and `node`.
fn indent_of(node: &SyntaxNode) -> String {
    node.prev_sibling_or_token()
        .and_then(SyntaxElement::into_token)
        .filter(|token| token.kind() == SyntaxKind::WHITE_SPACE.raw())
        .and_then(|whitespace| {
            let (_, indent) = whitespace.text().rsplit_once('\n')?;
            Some(indent.to_owned())
        })
        .unwrap_or_default()
}

/// Try to find an impl item that is a sibling of the given `struct_`.
/// Works on a best effort basis, if the impl block has any generics, it will not be considered.
fn find_sibling_impl_item(
    db: &RoverDb,
    struct_: &PsiNode<RsStructItem>,
) -> Option<PsiNode<RsImplItem>> {
    let declared_type = struct_.declared_type(db);
    struct_
        .context_strict::<AnyRsItemsOwner>(db)?
        .children_of_type::<PsiNode<RsImplItem>>(db)
        .into_iter()
        .find(|impl_| {
            let cached_impl = RsCachedImplItem::for_impl(db, impl_);
            let Some((type_, generics, const_generics)) = cached_impl.type_and_generics(db) else {
                return false;
            };
            cached_impl.is_inherent()
                && cached_impl.is_valid
                && !cached_impl.is_negative_impl
                && generics.is_empty()
                && const_generics.is_empty() // TODO: Support generics
                && type_.is_equivalent_to(Some(&declared_type))
        })
}
