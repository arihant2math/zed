//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/type/RsTypeHintsPresentationFactory.kt

use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::types::BoundElement;
use rover_core::types::consts::const_::{Const, CtConstParameter};
use rover_core::types::ty::{
    FnSig, Ty, TyAdt, TyAnon, TyArray, TyPointer, TyProjection, TyReference, TySlice,
    TyTraitObject, TyTuple, TyTypeParameter,
};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsConstParameter, RsTraitItem, RsTypeAlias, RsTypeParameter};

use crate::framework::InlayHintPresentation;

const PLACEHOLDER: &str = "…";
const FOLDING_THRESHOLD: usize = 3;

/// A generic argument a hint is built for: a type or a constant.
#[derive(Debug, Clone)]
enum HintKind {
    Ty(Ty),
    Const(Const),
}

/// Builds the presentation of a type for inlay hints: `: Foo<i32, …>` where nested type
/// arguments beyond [`FOLDING_THRESHOLD`] start collapsed and type names navigate to their
/// declarations.
pub struct RsTypeHintsPresentationFactory<'db> {
    db: &'db RoverDb,
    show_obvious_types: bool,
}

impl<'db> RsTypeHintsPresentationFactory<'db> {
    pub fn new(db: &'db RoverDb, show_obvious_types: bool) -> RsTypeHintsPresentationFactory<'db> {
        RsTypeHintsPresentationFactory {
            db,
            show_obvious_types,
        }
    }

    pub fn type_hint(&self, type_: &Ty) -> InlayHintPresentation {
        InlayHintPresentation::seq([
            self.text(Some(": ")),
            self.hint(&HintKind::Ty(type_.clone()), 1),
        ])
    }

    fn hint(&self, kind: &HintKind, level: usize) -> InlayHintPresentation {
        todo!()
    }

    fn function_type_hint(&self, fn_sig: &FnSig, level: usize) -> InlayHintPresentation {
        todo!()
    }

    fn tuple_type_hint(&self, type_: &TyTuple, level: usize) -> InlayHintPresentation {
        todo!()
    }

    fn tuple_types_hint(&self, types: &[Ty], level: usize) -> InlayHintPresentation {
        todo!()
    }

    fn adt_type_hint(&self, type_: &TyAdt, level: usize) -> InlayHintPresentation {
        todo!()
    }

    fn alias_type_hint(
        &self,
        bound_element: &BoundElement<PsiNode<RsTypeAlias>>,
        level: usize,
    ) -> InlayHintPresentation {
        todo!()
    }

    fn projection_type_hint(&self, type_: &TyProjection, level: usize) -> InlayHintPresentation {
        todo!()
    }

    fn with_generics_type_hint(
        &self,
        type_name_presentation: InlayHintPresentation,
        type_arguments: Vec<(Ty, PsiNode<RsTypeParameter>)>,
        const_arguments: Vec<(Const, PsiNode<RsConstParameter>)>,
        level: usize,
    ) -> InlayHintPresentation {
        todo!()
    }

    fn reference_type_hint(&self, type_: &TyReference, level: usize) -> InlayHintPresentation {
        todo!()
    }

    fn pointer_type_hint(&self, type_: &TyPointer, level: usize) -> InlayHintPresentation {
        todo!()
    }

    fn type_parameter_type_hint(&self, type_: &TyTypeParameter) -> InlayHintPresentation {
        todo!()
    }

    fn const_parameter_type_hint(&self, const_: &CtConstParameter) -> InlayHintPresentation {
        todo!()
    }

    fn array_type_hint(&self, type_: &TyArray, level: usize) -> InlayHintPresentation {
        todo!()
    }

    fn slice_type_hint(&self, type_: &TySlice, level: usize) -> InlayHintPresentation {
        todo!()
    }

    fn trait_object_type_hint(&self, type_: &TyTraitObject, level: usize) -> InlayHintPresentation {
        todo!()
    }

    fn anon_type_hint(&self, type_: &TyAnon, level: usize) -> InlayHintPresentation {
        todo!()
    }

    fn parameters_hint(&self, kinds: &[HintKind], level: usize) -> InlayHintPresentation {
        todo!()
    }

    fn trait_item_type_hint(
        &self,
        trait_: &BoundElement<PsiNode<RsTraitItem>>,
        level: usize,
        include_assoc: bool,
    ) -> InlayHintPresentation {
        todo!()
    }

    fn check_size(&self, level: usize, elements_count: usize) -> bool {
        level + elements_count > FOLDING_THRESHOLD
    }

    fn is_default_type_parameter(
        &self,
        argument: &Ty,
        parameter: &PsiNode<RsTypeParameter>,
    ) -> bool {
        todo!()
    }

    fn is_default_const_parameter(
        &self,
        argument: &Const,
        parameter: &PsiNode<RsConstParameter>,
    ) -> bool {
        todo!()
    }

    fn is_default_type_alias(&self, argument: &Ty, alias: &PsiNode<RsTypeAlias>) -> bool {
        todo!()
    }

    /// `prefix`, then `expanded` shown collapsed to [`PLACEHOLDER`] when `start_with_placeholder`
    /// is set, then `suffix`.
    fn collapsible(
        &self,
        prefix: InlayHintPresentation,
        expanded: InlayHintPresentation,
        suffix: InlayHintPresentation,
        start_with_placeholder: bool,
    ) -> InlayHintPresentation {
        InlayHintPresentation::seq([
            prefix,
            InlayHintPresentation::Collapsible {
                collapsed: Box::new(self.text(Some(PLACEHOLDER))),
                expanded: Box::new(expanded),
                starts_collapsed: start_with_placeholder,
            },
            suffix,
        ])
    }

    /// `presentation` navigating to `element` on click.
    fn psi_single_reference(
        &self,
        presentation: InlayHintPresentation,
        element: &AnyRsElement,
    ) -> InlayHintPresentation {
        todo!()
    }

    fn join(
        &self,
        presentations: Vec<InlayHintPresentation>,
        separator: &str,
    ) -> InlayHintPresentation {
        if separator.is_empty() {
            return InlayHintPresentation::seq(presentations);
        }
        let mut joined = Vec::with_capacity(presentations.len() * 2);
        for (index, presentation) in presentations.into_iter().enumerate() {
            if index != 0 {
                joined.push(self.text(Some(separator)));
            }
            joined.push(presentation);
        }
        InlayHintPresentation::seq(joined)
    }

    fn text(&self, text: Option<&str>) -> InlayHintPresentation {
        InlayHintPresentation::text(text.unwrap_or("?"))
    }
}
