//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/parameter/RsAsyncParameterInfoHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiElement;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;

use crate::framework::hints::{ParameterInfo, ParameterInfoItem};

/// The state of the parameter info popup the handlers render their items for, IntelliJ's
/// `ParameterInfoUIContext`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ParameterInfoUiContext {
    /// The index of the highlighted parameter, `None` if no parameter is current.
    pub current_parameter_index: Option<usize>,
    pub is_ui_component_enabled: bool,
}

/// Provides the signatures of the call at an offset and the current parameter in them,
/// IntelliJ's `ParameterInfoHandler`. Computing the signatures may resolve names, so callers
/// run [`RsAsyncParameterInfoHandler::parameter_info`] off the UI thread.
pub trait RsAsyncParameterInfoHandler {
    type ParameterOwner: PsiElement;
    type ParameterType;

    fn find_target_element(
        &self,
        db: &RoverDb,
        file: &RsFile,
        offset: TextSize,
    ) -> Option<Self::ParameterOwner>;

    fn calculate_parameter_info(
        &self,
        db: &RoverDb,
        element: &Self::ParameterOwner,
    ) -> Option<Vec<Self::ParameterType>>;

    /// The index of the current parameter for the caret at `offset`, `None` if there is none.
    fn update_parameter_info(
        &self,
        db: &RoverDb,
        parameter_owner: &Self::ParameterOwner,
        offset: TextSize,
        objects_to_view: &[Self::ParameterType],
    ) -> Option<usize>;

    fn update_ui(
        &self,
        p: &Self::ParameterType,
        context: &ParameterInfoUiContext,
    ) -> ParameterInfoItem;

    fn parameter_info(
        &self,
        db: &RoverDb,
        file: &RsFile,
        offset: TextSize,
    ) -> Option<ParameterInfo> {
        let element = self.find_target_element(db, file, offset)?;
        let items = self.calculate_parameter_info(db, &element)?;
        let current_parameter = self.update_parameter_info(db, &element, offset, &items);
        let context = ParameterInfoUiContext {
            current_parameter_index: current_parameter,
            is_ui_component_enabled: true,
        };
        Some(ParameterInfo {
            items: items
                .iter()
                .map(|item| self.update_ui(item, &context))
                .collect(),
            current_parameter,
        })
    }
}

pub fn update_ui(
    text: &str,
    range: TextRange,
    context: &ParameterInfoUiContext,
) -> ParameterInfoItem {
    ParameterInfoItem {
        text: text.to_owned(),
        highlight_range: (!range.is_empty()).then_some(range),
        disabled: !context.is_ui_component_enabled,
    }
}

pub fn get_argument_range(arguments: &[String], index: Option<usize>) -> TextRange {
    let Some(index) = index.filter(|&index| index < arguments.len()) else {
        return TextRange::EMPTY_RANGE;
    };
    let start: usize = arguments[..index].iter().map(|it| it.len() + 2).sum();
    TextRange::at(TextSize::new(start as u32), TextSize::of(&arguments[index]))
}

/// The index of the argument at `offset` in the list `arg_list`: the number of `delimiter`
/// tokens of the list that start before `offset`, IntelliJ's
/// `ParameterInfoUtils.getCurrentParameterIndex`.
pub fn get_current_parameter_index(
    db: &RoverDb,
    arg_list: &impl PsiElement,
    offset: TextSize,
    delimiter: SyntaxKind,
) -> usize {
    arg_list
        .syntax(db)
        .children_with_tokens()
        .take_while(|child| child.text_range().start() < offset)
        .filter(|child| child.kind() == delimiter.raw())
        .count()
}
