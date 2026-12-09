//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/type/RsExpressionTypeProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::utils::UtilsStringExt;
use rover_base::text::TextRange;
use rover_core::macros::{
    RsExpandedElementPsiElementExt, RsExpandedElementRsPossibleMacroCallExt,
    RsExpandedElementSyntaxTokenExt,
};
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{AnyRsItemElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::types::infer::{Adjustment, AdjustmentKind};
use rover_core::types::ty::Ty;
use rover_core::types::{
    ExtensionsRsExprExt, ExtensionsRsPatExt, ExtensionsRsPatFieldExt,
    ExtensionsRsStructLiteralFieldExt,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsPat, RsPatField, RsStructLiteralField};
use rover_syntax::red::SyntaxToken;
use rustc_hash::FxHashSet;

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
        let Some(parent) = pivot
            .find_expansion_element_or_self(db)
            .parent()
            .map(|parent| PsiNode::new(RsNode::from(parent)))
        else {
            return Vec::new();
        };
        parent
            .contexts(db)
            .take_while(|it| AnyRsItemElement::from_psi_node(it.clone()).is_none())
            .filter(|it| {
                let kind = it.raw_kind();
                RsExpr::can_cast(kind)
                    || RsPat::can_cast(kind)
                    || RsPatField::can_cast(kind)
                    || RsStructLiteralField::can_cast(kind)
            })
            .filter_map(|it| wrap_expanded_elements(db, it))
            .collect()
    }

    /// The HTML hint showing the type of `element`, together with its coerced type if
    /// adjustments apply to it.
    pub fn get_information_hint(&self, db: &RoverDb, element: &ExpressionTypeElement) -> String {
        let (type_, adjusted_type) = self.get_type(db, element);
        match adjusted_type {
            Some(adjusted_type) => {
                let (aligned_type, aligned_coerced) =
                    self.render_and_align_types(db, &type_, &adjusted_type);
                trim_indent(&RsBundle::message(
                    "hint.text.html.table.tr.td.style.color.type.td.td.style.font.family.monospace.td.tr.tr.td.style.color.coerced.type.td.td.style.font.family.monospace.td.tr.table.html",
                    &[&aligned_type, &aligned_coerced],
                ))
            }
            None => self.render_ty(db, &type_).escaped(),
        }
    }

    /// The type of `element` and, if adjustments apply to it, its adjusted types.
    pub fn get_type(
        &self,
        db: &RoverDb,
        element: &ExpressionTypeElement,
    ) -> (Ty, Option<AdjustedType>) {
        let (type_, adjustments) = self.get_type_and_adjustments(db, element);
        let deref_ty = adjustments
            .iter()
            .take_while(|it| matches!(it.kind, AdjustmentKind::Deref { .. }))
            .last()
            .map_or_else(|| type_.clone(), |it| it.target.clone());
        match adjustments.last() {
            Some(last) => {
                let adjusted = AdjustedType {
                    deref_ty,
                    final_ty: last.target.clone(),
                };
                (type_, Some(adjusted))
            }
            None => (type_, None),
        }
    }

    fn get_type_and_adjustments(
        &self,
        db: &RoverDb,
        element: &ExpressionTypeElement,
    ) -> (Ty, Vec<Adjustment>) {
        let element = match element {
            ExpressionTypeElement::InMacroCall(fake) => &fake.element_in_macro_expansion,
            ExpressionTypeElement::Element(element) => element,
        };
        if let Some(expr) = element.cast::<RsExpr>() {
            (expr.type_(db), expr.adjustments(db))
        } else if let Some(pat) = element.cast::<RsPat>() {
            (pat.type_(db), Vec::new())
        } else if let Some(field) = element.cast::<RsPatField>() {
            (field.type_(db), Vec::new())
        } else if let Some(field) = element.cast::<RsStructLiteralField>() {
            (field.type_(db), field.adjustments(db))
        } else {
            tracing::error!("Unexpected element type: {:?}", element.kind());
            (Ty::unknown(), Vec::new())
        }
    }

    fn render_ty(&self, db: &RoverDb, ty: &Ty) -> String {
        ty.render(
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
            true,
            false,
        )
    }

    fn render_and_align_types(
        &self,
        db: &RoverDb,
        type_: &Ty,
        adjusted_type: &AdjustedType,
    ) -> (String, String) {
        let (l1, _, l3) = self.align_types_with_ty3(
            &self.render_ty(db, type_),
            &self.render_ty(db, &adjusted_type.deref_ty),
            &self.render_ty(db, &adjusted_type.final_ty),
        );

        let ty1_aligned = format!("{}{}", nbsp(l1.alignment), l1.text.escaped());
        let ty3_aligned = format!("{}{}", nbsp(l3.alignment), l3.text.escaped());

        (ty1_aligned, ty3_aligned)
    }

    fn align_types_with_ty3(
        &self,
        ty1: &str,
        ty2: &str,
        ty3: &str,
    ) -> (AlignedType, AlignedType, AlignedType) {
        let (t1, t2) = self.align_types(ty1, ty2);
        let (t2a, t3) = self.align_types(ty2, ty3);

        let diff = t2a.alignment - t2.alignment;
        if diff > 0 {
            (t1.adjust(diff), t2a, t3)
        } else {
            (t1, t2, t3.adjust(-diff))
        }
    }

    fn align_types(&self, ty1: &str, ty2: &str) -> (AlignedType, AlignedType) {
        let ty1_alignment = utf16_index_of(ty2, ty1).unwrap_or(0);
        let ty2_alignment = utf16_index_of(ty1, ty2).unwrap_or(0);

        (
            AlignedType {
                text: ty1.to_owned(),
                alignment: ty1_alignment,
            },
            AlignedType {
                text: ty2.to_owned(),
                alignment: ty2_alignment,
            },
        )
    }
}

fn utf16_index_of(haystack: &str, needle: &str) -> Option<isize> {
    let byte_index = haystack.find(needle)?;
    Some(haystack[..byte_index].encode_utf16().count() as isize)
}

fn nbsp(count: isize) -> String {
    "\u{00A0}".repeat(count.max(0) as usize)
}

/// Kotlin's `String.trimIndent`.
fn trim_indent(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let min_indent = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    let last = lines.len() - 1;
    lines
        .iter()
        .enumerate()
        .filter(|(index, line)| !((*index == 0 || *index == last) && line.trim().is_empty()))
        .map(|(_, line)| line.get(min_indent..).unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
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
    match element.find_macro_call_expanded_from_non_recursive(db) {
        Some(macro_call) => {
            let range_in_macro_call = macro_call
                .map_range_from_expansion_to_call_body_strict(db, element.text_range())?;
            Some(ExpressionTypeElement::InMacroCall(MyFakePsiElement {
                element_in_macro_expansion: element,
                text_range_in_macro_call: range_in_macro_call,
            }))
        }
        None => Some(ExpressionTypeElement::Element(element)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_indent_strips_common_indent_and_blank_edges() {
        assert_eq!(
            trim_indent("\n    <a>\n      b\n    </a>\n    "),
            "<a>\n  b\n</a>"
        );
    }

    #[test]
    fn aligns_types_on_containment() {
        let provider = RsExpressionTypeProvider;
        let (t1, t2, t3) = provider.align_types_with_ty3("S", "&S", "&&S");
        assert_eq!((t1.alignment, t2.alignment, t3.alignment), (2, 1, 0));
    }
}
