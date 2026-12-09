//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/parameter/RsStructLiteralParameterInfoHandler.kt

use rover_base::text::TextSize;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsStructLiteralBody;

use crate::framework::hints::ParameterInfoItem;
use crate::hints::parameter::rs_async_parameter_info_handler::{
    ParameterInfoUiContext, RsAsyncParameterInfoHandler, get_argument_range, update_ui,
};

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
        todo!()
    }

    fn calculate_parameter_info(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsStructLiteralBody>,
    ) -> Option<Vec<Description>> {
        todo!()
    }

    fn update_parameter_info(
        &self,
        db: &RoverDb,
        parameter_owner: &PsiNode<RsStructLiteralBody>,
        offset: TextSize,
        objects_to_view: &[Description],
    ) -> Option<usize> {
        todo!()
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
    todo!()
}
