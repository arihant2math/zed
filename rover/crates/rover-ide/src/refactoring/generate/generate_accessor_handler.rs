//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/GenerateAccessorHandler.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{
    RsNamedElement, RsStructItemExt, RsTraitOrImplExt, RsVisibility, RsVisible,
};
use rover_core::types::Substitution;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsImplItem, RsStructItem};

use crate::framework::refactoring::RefactoringContext;
use crate::refactoring::generate::base_generate_handler::BaseGenerateHandler;
use crate::refactoring::generate::struct_member::StructMember;

/// A [`BaseGenerateHandler`] generating accessors for the private fields of a struct with named
/// fields. Implementors get their [`BaseGenerateHandler`] implementation from the blanket impl,
/// so they must not implement it themselves; `dialog_title` is declared here.
pub trait GenerateAccessorHandler {
    fn dialog_title(&self) -> &str;

    /// Return the method name of an accessor for the given field.
    fn method_name(&self, member: &StructMember) -> String;

    fn generate_accessors(
        &self,
        ctx: &mut RefactoringContext<'_>,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
    ) -> Option<Vec<PsiNode<RsFunction>>>;
}

impl<T: GenerateAccessorHandler> BaseGenerateHandler for T {
    fn dialog_title(&self) -> &str {
        GenerateAccessorHandler::dialog_title(self)
    }

    fn is_struct_valid(&self, db: &RoverDb, struct_: &PsiNode<RsStructItem>) -> bool {
        if struct_.is_tuple_struct(db) {
            return false;
        }
        struct_
            .block_fields(db)
            .is_some_and(|it| !it.named_field_decl_list(db).is_empty())
    }

    fn is_field_valid(
        &self,
        db: &RoverDb,
        member: &StructMember,
        impl_: Option<&PsiNode<RsImplItem>>,
    ) -> bool {
        if member.field.visibility(db) == RsVisibility::Public {
            return false;
        }
        let method_name = self.method_name(member);
        impl_.is_none_or(|impl_| {
            impl_
                .expanded_members(db)
                .iter()
                .all(|it| it.name(db).is_none_or(|name| name != method_name))
        })
    }

    fn perform_refactoring(
        &self,
        ctx: &mut RefactoringContext<'_>,
        struct_: &PsiNode<RsStructItem>,
        impl_block: Option<&PsiNode<RsImplItem>>,
        chosen_fields: &[StructMember],
        substitution: &Substitution,
    ) {
        let methods =
            self.generate_accessors(ctx, struct_, impl_block, chosen_fields, substitution);
        if let Some(method) = methods.as_ref().and_then(|it| it.first()) {
            let offset = method.text_range().start();
            ctx.editor.move_caret_to_offset(offset);
        }
    }
}
