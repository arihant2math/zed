//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/parameter/RsGenericParameterInfoHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsGenericParameter;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsTypeArgumentList;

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
        todo!()
    }

    fn update_parameter_info(
        &self,
        db: &RoverDb,
        parameter_owner: &PsiNode<RsTypeArgumentList>,
        offset: TextSize,
        objects_to_view: &[HintLine],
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
    todo!()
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
    todo!()
}

/// Not `None` when complicated parts of where exist, i.e. `where i32: SomeTrait<T>` or
/// `where Option<T>: SomeTrait`.
fn second_line(db: &RoverDb, params: &[AnyRsGenericParameter]) -> Option<HintLine> {
    todo!()
}

fn calculate_range(strings: &[String], index: usize) -> TextRange {
    // plus ", "
    let start: usize = strings[..index].iter().map(|it| it.len() + 2).sum();
    TextRange::at(TextSize::new(start as u32), TextSize::of(&strings[index]))
}
