//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/parameter/RsGenericParameterInfoHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::presentation::{PsiRenderingOptions, RsPsiRenderer, RsPsiRendererExt};
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, AnyRsGenericParameter, RsGenericDeclarationExt, RsNamedElement,
    RsReferenceElement, RsTraitItemExt, RsTraitRefExt, RsTypeParameterExt, RsTypeReferenceExt,
};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsMethodCall, RsPath, RsPathType, RsTypeArgumentList};

use crate::framework::action::find_element_at;
use crate::framework::hints::ParameterInfoItem;
use crate::hints::parameter::rs_async_parameter_info_handler::{
    ParameterInfoUiContext, RsAsyncParameterInfoHandler, get_current_parameter_index,
};

const WHERE_PREFIX: &str = "where ";

pub struct RsGenericParameterInfoHandler;

impl RsAsyncParameterInfoHandler for RsGenericParameterInfoHandler {
    type ParameterOwner = PsiNode<RsTypeArgumentList>;
    type ParameterType = HintLine;

    fn find_target_element(
        &self,
        db: &RoverDb,
        file: &RsFile,
        offset: TextSize,
    ) -> Option<PsiNode<RsTypeArgumentList>> {
        find_except_colon_colon(db, file, offset)
    }

    fn calculate_parameter_info(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsTypeArgumentList>,
    ) -> Option<Vec<HintLine>> {
        let parent = element.parent(db)?;
        let resolved = match parent.kind() {
            SyntaxKind::METHOD_CALL => parent.cast::<RsMethodCall>()?.reference(db)?.resolve(db)?,
            SyntaxKind::PATH => parent.cast::<RsPath>()?.reference(db)?.resolve(db)?,
            _ => return None,
        };
        let generic_declaration = resolved.cast::<AnyRsGenericDeclaration>()?;
        let params_with_bounds = generic_declaration.get_generic_parameters(db, false, true, true);
        if params_with_bounds.is_empty() {
            return None;
        }
        Some(
            [
                Some(first_line(db, &params_with_bounds)),
                second_line(db, &params_with_bounds),
            ]
            .into_iter()
            .flatten()
            .collect(),
        )
    }

    fn update_parameter_info(
        &self,
        db: &RoverDb,
        parameter_owner: &PsiNode<RsTypeArgumentList>,
        offset: TextSize,
        _objects_to_view: &[HintLine],
    ) -> Option<usize> {
        Some(get_current_parameter_index(
            db,
            parameter_owner,
            offset,
            SyntaxKind::COMMA,
        ))
    }

    fn update_ui(&self, p: &HintLine, context: &ParameterInfoUiContext) -> ParameterInfoItem {
        let range = p.get_range(context.current_parameter_index);
        ParameterInfoItem {
            text: p.present_text.clone(),
            highlight_range: (!range.is_empty()).then_some(range),
            disabled: false,
        }
    }
}

/// Avoids the hint on `::` before `<>`.
fn find_except_colon_colon(
    db: &RoverDb,
    file: &RsFile,
    offset: TextSize,
) -> Option<PsiNode<RsTypeArgumentList>> {
    let element = find_element_at(&file.syntax(db), offset)?;
    if element.kind() == SyntaxKind::COLONCOLON.raw() {
        return None;
    }
    PsiNode::new(RsNode::from(element.parent()?)).ancestor_or_self(db)
}

/// Stores the text representation and ranges for parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HintLine {
    pub present_text: String,
    ranges: Vec<TextRange>,
}

impl HintLine {
    pub fn new(present_text: String, ranges: Vec<TextRange>) -> HintLine {
        HintLine {
            present_text,
            ranges,
        }
    }

    pub fn get_range(&self, index: Option<usize>) -> TextRange {
        index
            .and_then(|index| self.ranges.get(index))
            .copied()
            .unwrap_or(TextRange::EMPTY_RANGE)
    }
}

/// Calculates the text representation and ranges for parameters.
fn first_line(db: &RoverDb, params: &[AnyRsGenericParameter]) -> HintLine {
    let renderer = RsPsiRenderer::new(PsiRenderingOptions {
        render_lifetimes: false,
        ..PsiRenderingOptions::default()
    });
    let split: Vec<String> = params
        .iter()
        .map(|param| match param {
            AnyRsGenericParameter::TypeParameter(param) => {
                let Some(name) = param.name(db) else {
                    return String::new();
                };
                // `?Sized`, if needed, in separate val, `Sized` shouldn't be shown
                let q_sized_bound = (!param.is_sized(db)).then(|| "?Sized".to_owned());
                let declared_bounds = param
                    .bounds(db)
                    .into_iter()
                    .filter_map(|it| it.bound(db)?.trait_ref(db))
                    .filter(|trait_ref| {
                        trait_ref
                            .resolve_to_bound_trait(db)
                            .is_some_and(|it| !it.element.is_sized_trait(db))
                    })
                    .filter_map(|trait_ref| Some(trait_ref.path(db)?.text(db)));
                let all_bounds: Vec<String> =
                    q_sized_bound.into_iter().chain(declared_bounds).collect();
                if all_bounds.is_empty() {
                    name.to_string()
                } else {
                    format!("{name}: {}", all_bounds.join(" + "))
                }
            }
            AnyRsGenericParameter::ConstParameter(param) => {
                let type_reference = param
                    .type_reference(db)
                    .map(|it| format!(": {}", renderer.render_type_reference(db, &it)))
                    .unwrap_or_default();
                let name = param.name(db);
                format!("const {}{type_reference}", name.as_deref().unwrap_or("_"))
            }
            AnyRsGenericParameter::LifetimeParameter(_) => unreachable!(),
        })
        .collect();
    HintLine::new(
        split.join(", "),
        (0..split.len())
            .map(|index| calculate_range(&split, index))
            .collect(),
    )
}

/// Not `None` when complicated parts of where exist, i.e. `where i32: SomeTrait<T>` or
/// `where Option<T>: SomeTrait`.
fn second_line(db: &RoverDb, params: &[AnyRsGenericParameter]) -> Option<HintLine> {
    let owner = params
        .first()
        .and_then(|it| it.parent(db)?.parent(db))
        .and_then(AnyRsGenericDeclaration::from_psi_node);
    let where_preds = owner.map(|it| it.where_preds(db)).unwrap_or_default();
    // retain specific preds
    let split: Vec<String> = where_preds
        .into_iter()
        .filter(|pred| {
            let resolved = pred
                .type_reference(db)
                .and_then(|it| it.skip_parens(db).cast::<RsPathType>())
                .and_then(|it| it.path(db)?.reference(db)?.resolve(db))
                .and_then(|it| it.cast::<AnyRsGenericParameter>());
            !resolved.is_some_and(|it| params.contains(&it))
        })
        .map(|pred| pred.text(db))
        .collect();
    if split.is_empty() {
        return None;
    }
    let where_range = TextRange::up_to(TextSize::of(WHERE_PREFIX));
    Some(HintLine::new(
        format!("{WHERE_PREFIX}{}", split.join(", ")),
        vec![where_range; split.len()],
    ))
}

fn calculate_range(strings: &[String], index: usize) -> TextRange {
    // plus ", "
    let start: usize = strings[..index].iter().map(|it| it.len() + 2).sum();
    TextRange::at(TextSize::new(start as u32), TextSize::of(&strings[index]))
}
