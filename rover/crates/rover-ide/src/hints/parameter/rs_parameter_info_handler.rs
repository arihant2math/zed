//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/parameter/RsParameterInfoHandler.kt

use rover_base::text::TextSize;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::PsiElementExt;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsValueArgumentList;

use crate::framework::hints::ParameterInfoItem;
use crate::hints::parameter::rs_async_parameter_info_handler::{
    ParameterInfoUiContext, RsAsyncParameterInfoHandler, get_argument_range,
    get_current_parameter_index, update_ui,
};
use crate::utils::call_info::CallInfo;

/// Provides functions/methods arguments hint.
pub struct RsParameterInfoHandler;

impl RsAsyncParameterInfoHandler for RsParameterInfoHandler {
    type ParameterOwner = PsiNode<RsValueArgumentList>;
    type ParameterType = RsArgumentsDescription;

    fn find_target_element(
        &self,
        db: &RoverDb,
        file: &RsFile,
        offset: TextSize,
    ) -> Option<PsiNode<RsValueArgumentList>> {
        todo!()
    }

    fn calculate_parameter_info(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsValueArgumentList>,
    ) -> Option<Vec<RsArgumentsDescription>> {
        RsArgumentsDescription::find_description(db, element).map(|it| vec![it])
    }

    fn update_parameter_info(
        &self,
        db: &RoverDb,
        parameter_owner: &PsiNode<RsValueArgumentList>,
        offset: TextSize,
        objects_to_view: &[RsArgumentsDescription],
    ) -> Option<usize> {
        if parameter_owner.start_offset() == offset {
            None
        } else {
            Some(get_current_parameter_index(
                db,
                parameter_owner,
                offset,
                SyntaxKind::COMMA,
            ))
        }
    }

    fn update_ui(
        &self,
        p: &RsArgumentsDescription,
        context: &ParameterInfoUiContext,
    ) -> ParameterInfoItem {
        let range = get_argument_range(&p.arguments, context.current_parameter_index);
        update_ui(&p.present_text, range, context)
    }
}

/// Holds information about arguments from func/method declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsArgumentsDescription {
    pub arguments: Vec<String>,
    pub present_text: String,
}

impl RsArgumentsDescription {
    pub fn new(arguments: Vec<String>) -> RsArgumentsDescription {
        let present_text = if arguments.is_empty() {
            "<no arguments>".to_owned()
        } else {
            arguments.join(", ")
        };
        RsArgumentsDescription {
            arguments,
            present_text,
        }
    }

    /// Finds the declaration of the func/method and creates a description of its arguments.
    pub fn find_description(
        db: &RoverDb,
        args: &PsiNode<RsValueArgumentList>,
    ) -> Option<RsArgumentsDescription> {
        todo!()
    }
}
