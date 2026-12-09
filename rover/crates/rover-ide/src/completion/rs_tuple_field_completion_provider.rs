//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsTupleFieldCompletionProvider.kt

use std::sync::Arc;

use rover_base::icons::RsIcons;
use rover_base::user_data::Key;
use rover_core::lang_core::DbPsiPattern;
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::completion_utils::safe_get_original_or_self;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::RsMethodOrFieldExt;
use rover_core::resolve::KnownItems;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::{Ty, TyKind, TyTuple};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsFieldLookup};
use rover_syntax::pattern::{ProcessingContext, psi_element_of, psi_element_of_kind};
use rustc_hash::FxHashSet;

use crate::completion::lookup_elements::{
    CompletionEntity, create_lookup_element_completion_entity,
};
use crate::completion::rs_common_completion_provider::RsCompletionContext;
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_lookup_element::{ElementKind, RsLookupElementProperties};
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertHandler, InsertionContext,
    LookupElement,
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
        _parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(info) = context.get(&TUPLE_FIELD_INFO) else {
            return;
        };
        let (field_lookup, ty) = &*info;

        let completion_context = RsCompletionContext::new(
            db,
            AnyRsElement::from_psi_node(field_lookup.psi()),
            field_lookup
                .parent_dot_expr(db)
                .upcast()
                .cast::<RsExpr>()
                .and_then(|expr| expr.expected_type_coercable(db)),
            false,
        );

        let insert_handler: Arc<dyn InsertHandler> = Arc::new(NoInsertHandler);
        let elements = ty.types.iter().enumerate().map(|(index, ty)| {
            create_lookup_element_completion_entity(
                db,
                &TupleFieldCompletionEntity {
                    index,
                    ty: ty.clone(),
                },
                &completion_context,
                None,
                insert_handler.clone(),
            )
        });
        result.add_all_elements(elements);
    }
}

struct NoInsertHandler;

impl InsertHandler for NoInsertHandler {
    fn handle_insert(&self, _context: &mut InsertionContext<'_>, _item: &LookupElement) {}
}

impl RsCompletionProvider for RsTupleFieldCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        let pattern = psi_element_of_kind(SyntaxKind::IDENTIFIER.raw())
            .with_parent(psi_element_of::<RsFieldLookup>());
        DbPsiPattern::new(pattern, "TupleType", |db, element, context| {
            let Some(field_lookup) = element
                .parent()
                .and_then(|parent| PsiNode::new(RsNode::from(parent)).cast::<RsFieldLookup>())
            else {
                return false;
            };
            let field_lookup = safe_get_original_or_self(db, &field_lookup);
            let ty = field_lookup.receiver(db).type_(db);
            let TyKind::Tuple(tuple) = ty.kind() else {
                return false;
            };
            context.put(&TUPLE_FIELD_INFO, (field_lookup, tuple.clone()));
            true
        })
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
        _context: &RsCompletionContext<'_>,
    ) -> LookupElement {
        LookupElement::create(self.index.to_string())
            .bold()
            .with_type_text(self.ty.render(
                db,
                None,
                usize::MAX,
                "<unknown>",
                "<anonymous>",
                "'<unknown>",
                "<unknown>",
                "{integer}",
                "{float}",
                &FxHashSet::default(),
                true,
                false,
                false,
                false,
            ))
            .with_icon(RsIcons::FIELD)
    }
}
