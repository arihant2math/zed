//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsTupleFieldCompletionProvider.kt

use rover_base::user_data::Key;
use rover_core::lang_core::DbPsiPattern;
use rover_core::psi::element::PsiNode;
use rover_core::resolve::KnownItems;
use rover_core::types::ty::{Ty, TyTuple};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFieldLookup;
use rover_syntax::pattern::ProcessingContext;

use crate::completion::lookup_elements::CompletionEntity;
use crate::completion::rs_common_completion_provider::RsCompletionContext;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_lookup_element::{ElementKind, RsLookupElementProperties};
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, LookupElement,
};

/// Completes the indices of tuple fields: `tuple.0`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsTupleFieldCompletionProvider;

/// The field lookup at the caret and the tuple type of its receiver, saved by the pattern.
static TUPLE_FIELD_INFO: Key<(PsiNode<RsFieldLookup>, TyTuple)> = Key::new("TUPLE_FIELD_INFO");

impl CompletionProvider for RsTupleFieldCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}

impl RsCompletionProvider for RsTupleFieldCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        todo!()
    }
}

/// The tuple field `index` of type `ty`.
struct TupleFieldCompletionEntity {
    index: usize,
    ty: Ty,
}

impl CompletionEntity for TupleFieldCompletionEntity {
    fn ret_ty(&self, _db: &RoverDb, _items: &KnownItems) -> Option<Ty> {
        Some(self.ty.clone())
    }

    fn get_base_lookup_element_properties(
        &self,
        _db: &RoverDb,
        _context: &RsCompletionContext<'_>,
    ) -> RsLookupElementProperties {
        RsLookupElementProperties {
            element_kind: ElementKind::FieldDecl,
            ..RsLookupElementProperties::default()
        }
    }

    fn create_base_lookup_element(
        &self,
        db: &RoverDb,
        context: &RsCompletionContext<'_>,
    ) -> LookupElement {
        todo!()
    }
}
