//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/parameter/RsStructLiteralParameterInfoHandler.kt

use rover_base::text::TextSize;
use rover_core::presentation::RsPsiRendererRsTypeReferenceExt;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsFieldsOwner, PsiElementSyntaxElementExt, RsFieldsOwner, RsFieldsOwnerExt, RsNamedElement,
    RsReferenceElement, RsReferenceElementBase,
};
use rover_core::psi::rs_file::RsFile;
use rover_core::resolve::ref_::RsPathReferenceImplExt;
use rover_core::types::Substitution;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::TyKind;
use rover_db::RoverDb;
use rover_syntax::ast_ext::AstExt;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsExpr, RsStructLiteral, RsStructLiteralBody, RsStructLiteralField,
};
use rover_syntax::red::SyntaxElement;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::framework::action::find_element_at;
use crate::framework::hints::ParameterInfoItem;
use crate::hints::parameter::rs_async_parameter_info_handler::{
    ParameterInfoUiContext, RsAsyncParameterInfoHandler, get_argument_range, update_ui,
};
use crate::utils::search_by_offset::SearchByOffsetPsiFileExt;

pub struct RsStructLiteralParameterInfoHandler;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub type_: String,
}

impl RsAsyncParameterInfoHandler for RsStructLiteralParameterInfoHandler {
    type ParameterOwner = PsiNode<RsStructLiteralBody>;
    type ParameterType = Description;

    fn find_target_element(
        &self,
        db: &RoverDb,
        file: &RsFile,
        offset: TextSize,
    ) -> Option<PsiNode<RsStructLiteralBody>> {
        let element = find_element_at(&file.syntax(db), offset)?;
        let parent = PsiNode::new(RsNode::from(element.parent()?));
        parent.ancestor_or_self(db)
    }

    fn calculate_parameter_info(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsStructLiteralBody>,
    ) -> Option<Vec<Description>> {
        let struct_literal = element.parent(db)?.cast::<RsStructLiteral>()?;
        let struct_ = struct_literal
            .path(db)?
            .reference(db)?
            .deep_resolve(db)?
            .cast::<AnyRsFieldsOwner>()?;
        struct_.block_fields(db)?;
        let subst = match struct_literal.cast::<RsExpr>()?.type_(db).kind() {
            TyKind::Adt(adt) => adt.type_parameter_values(db),
            _ => Substitution::empty(),
        };
        let fields = struct_
            .named_fields(db)
            .into_iter()
            .map(|it| Field {
                name: it.name(db).map(String::from).unwrap_or_default(),
                type_: it.type_reference(db).map_or_else(
                    || "_".to_owned(),
                    |it| it.get_stub_only_text(db, &subst, true, false),
                ),
            })
            .collect();
        Some(vec![Description { fields }])
    }

    fn update_parameter_info(
        &self,
        db: &RoverDb,
        parameter_owner: &PsiNode<RsStructLiteralBody>,
        offset: TextSize,
        objects_to_view: &[Description],
    ) -> Option<usize> {
        let [description] = objects_to_view else {
            return None;
        };
        let declared_fields = || description.fields.iter().map(|it| it.name.as_str());

        let fields: FxHashSet<SmolStr> = parameter_owner
            .syntax_node(db)
            .struct_literal_field_list()
            .filter_map(|it| PsiNode::new(it).reference_name(db))
            .collect();
        let current_field = find_current_field_name(db, parameter_owner, offset);

        match current_field {
            Some(current_field) => declared_fields().position(|it| it == current_field),
            None if declared_fields().count() == fields.len() => Some(0),
            None => declared_fields().position(|it| !fields.contains(it)),
        }
    }

    fn update_ui(&self, p: &Description, context: &ParameterInfoUiContext) -> ParameterInfoItem {
        let fields_text: Vec<String> = p
            .fields
            .iter()
            .map(|it| format!("{}: {}", it.name, it.type_))
            .collect();
        let text = fields_text.join(", ");
        let text = if text.is_empty() {
            "<no fields>"
        } else {
            &text
        };
        let range = get_argument_range(&fields_text, context.current_parameter_index);
        update_ui(text, range, context)
    }
}

fn find_current_field_name(
    db: &RoverDb,
    struct_literal: &PsiNode<RsStructLiteralBody>,
    offset: TextSize,
) -> Option<String> {
    let file = struct_literal.containing_file(db)?;
    let file = file.as_file()?;
    let element1 = file.find_element_at_ignore_whitespace_before(db, offset)?;
    let element1 = SyntaxElement::from(element1);
    let element2 = element1.get_prev_non_whitespace_sibling();
    let field = ancestor_or_self_field(&element1)
        .or_else(|| element2.as_ref().and_then(ancestor_or_self_field))?;
    PsiNode::new(field).reference_name(db).map(String::from)
}

fn ancestor_or_self_field(element: &SyntaxElement) -> Option<RsStructLiteralField> {
    element
        .ancestors()
        .find_map(|it| RsStructLiteralField::cast(it.as_node()?.clone()))
}
