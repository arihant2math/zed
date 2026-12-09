//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/type/RsExpressionTypeProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::types::infer::Adjustment;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

/// The types of the expressions, patterns and fields around the caret: "Show Expression Type".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsExpressionTypeProvider;

impl RsExpressionTypeProvider {
    pub fn get_error_hint(&self) -> String {
        RsBundle::message("hint.text.select.expression", &[])
    }

    /// The expressions, patterns, pattern fields and struct literal fields containing `pivot`,
    /// innermost first, up to the enclosing item. Elements expanded from a macro call are
    /// mapped back to their range in the macro call body.
    pub fn get_expressions_at(
        &self,
        db: &RoverDb,
        pivot: &SyntaxToken,
    ) -> Vec<ExpressionTypeElement> {
        todo!()
    }

    /// The HTML hint showing the type of `element`, together with its coerced type if
    /// adjustments apply to it.
    pub fn get_information_hint(&self, db: &RoverDb, element: &ExpressionTypeElement) -> String {
        todo!()
    }

    /// The type of `element` and, if adjustments apply to it, its adjusted types.
    pub fn get_type(
        &self,
        db: &RoverDb,
        element: &ExpressionTypeElement,
    ) -> (Ty, Option<AdjustedType>) {
        todo!()
    }

    fn get_type_and_adjustments(
        &self,
        db: &RoverDb,
        element: &ExpressionTypeElement,
    ) -> (Ty, Vec<Adjustment>) {
        todo!()
    }

    fn render_ty(&self, db: &RoverDb, ty: &Ty) -> String {
        todo!()
    }

    fn render_and_align_types(
        &self,
        db: &RoverDb,
        type_: &Ty,
        adjusted_type: &AdjustedType,
    ) -> (String, String) {
        todo!()
    }

    fn align_types_with_ty3(
        &self,
        ty1: &str,
        ty2: &str,
        ty3: &str,
    ) -> (AlignedType, AlignedType, AlignedType) {
        todo!()
    }

    fn align_types(&self, ty1: &str, ty2: &str) -> (AlignedType, AlignedType) {
        todo!()
    }
}

/// The types of an element after its adjustments: `deref_ty` after the leading auto-derefs,
/// `final_ty` after all of them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AdjustedType {
    pub deref_ty: Ty,
    pub final_ty: Ty,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct AlignedType {
    text: String,
    alignment: isize,
}

impl AlignedType {
    fn adjust(&self, offset: isize) -> AlignedType {
        AlignedType {
            text: self.text.clone(),
            alignment: self.alignment + offset,
        }
    }
}

/// An element [`RsExpressionTypeProvider`] shows the type of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExpressionTypeElement {
    Element(PsiNode<RsNode>),
    /// An element of a macro expansion shown at its range in the macro call body.
    InMacroCall(MyFakePsiElement),
}

impl ExpressionTypeElement {
    pub fn text_range(&self) -> TextRange {
        match self {
            ExpressionTypeElement::Element(element) => element.text_range(),
            ExpressionTypeElement::InMacroCall(fake) => fake.text_range_in_macro_call,
        }
    }

    pub fn text(&self, db: &RoverDb) -> String {
        match self {
            ExpressionTypeElement::Element(element) => element.text(db),
            ExpressionTypeElement::InMacroCall(fake) => fake.element_in_macro_expansion.text(db),
        }
    }

    pub fn parent(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        match self {
            ExpressionTypeElement::Element(element) => element.parent(db),
            ExpressionTypeElement::InMacroCall(fake) => fake.element_in_macro_expansion.parent(db),
        }
    }
}

/// An element of a macro expansion together with the range in the macro call body it is
/// expanded from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MyFakePsiElement {
    pub element_in_macro_expansion: PsiNode<RsNode>,
    pub text_range_in_macro_call: TextRange,
}

/// Follows macro expansions: an element expanded from a macro call becomes a
/// [`MyFakePsiElement`] at its range in the call body, or `None` if there is no such range.
fn wrap_expanded_elements(db: &RoverDb, element: PsiNode<RsNode>) -> Option<ExpressionTypeElement> {
    todo!()
}
