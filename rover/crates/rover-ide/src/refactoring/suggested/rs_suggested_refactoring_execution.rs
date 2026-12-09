//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/suggested/RsSuggestedRefactoringExecution.kt

use std::any::Any;

use rover_db::RoverDb;
use rover_db::edit::PsiTransaction;
use rover_syntax::generated::nodes::{RsExpr, RsFunction};

use crate::framework::suggested_refactoring::{
    NewParameterValue, SuggestedChangeSignatureData, SuggestedRefactoringExecution,
    SuggestedRefactoringSupport,
};
use crate::refactoring::change_signature::{
    Parameter, ParameterProperty, RsChangeFunctionSignatureConfig, RsChangeSignatureProcessor,
};
use crate::refactoring::suggested::RsSuggestedRefactoringSupport;

#[derive(Debug, Clone, Copy)]
pub struct RsSuggestedRefactoringExecution {
    support: RsSuggestedRefactoringSupport,
}

impl RsSuggestedRefactoringExecution {
    pub fn new(support: RsSuggestedRefactoringSupport) -> RsSuggestedRefactoringExecution {
        RsSuggestedRefactoringExecution { support }
    }
}

impl SuggestedRefactoringExecution for RsSuggestedRefactoringExecution {
    fn refactoring_support(&self) -> &dyn SuggestedRefactoringSupport {
        &self.support
    }

    fn prepare_change_signature(
        &self,
        db: &RoverDb,
        data: &SuggestedChangeSignatureData,
    ) -> Option<Box<dyn Any>> {
        let function = data.declaration.cast::<RsFunction>()?;
        Some(Box::new(RsChangeFunctionSignatureConfig::create(
            db, &function,
        )))
    }

    fn perform_change_signature(
        &self,
        db: &RoverDb,
        data: &SuggestedChangeSignatureData,
        new_parameter_values: &[NewParameterValue],
        prepared_data: Option<&dyn Any>,
    ) {
        // `config` holds the modified configuration changed by the user
        let Some(config) =
            prepared_data.and_then(|it| it.downcast_ref::<RsChangeFunctionSignatureConfig>())
        else {
            return;
        };
        let Some(function) = data.declaration.cast::<RsFunction>() else {
            return;
        };

        // At this point, function is restored to its old state.
        // We need to create a new config which contains the original function,
        // but which has other attributes set to the modified configuration.
        let mut original_config = RsChangeFunctionSignatureConfig::create(db, &function);

        // We only care about attributes which change triggers the suggested refactoring dialog.
        // Currently it is name and parameters.
        original_config.name = config.name.clone();

        let old_signature = &data.old_signature;
        let new_signature = &data.new_signature;

        // We need to mark "new" parameters with the new parameter index and find parameters swaps.
        let mut new_parameter_index = 0;
        original_config.parameters = new_signature
            .parameters
            .iter()
            .zip(&config.parameters)
            .map(|(signature_parameter, parameter)| {
                let old_parameter = old_signature.parameter_by_id(signature_parameter.id);
                let index = old_parameter.map(|it| old_signature.parameter_index(it));

                let default_value = if old_parameter.is_none() {
                    let new_parameter = new_parameter_values.get(new_parameter_index);
                    new_parameter_index += 1;
                    match new_parameter {
                        Some(NewParameterValue::Expression(expression)) => {
                            ParameterProperty::from_item(expression.cast::<RsExpr>())
                        }
                        _ => ParameterProperty::Empty,
                    }
                } else {
                    ParameterProperty::Empty
                };

                Parameter::new(
                    parameter.factory,
                    parameter.pat_text.clone(),
                    parameter.type_.clone(),
                    index,
                    default_value,
                )
            })
            .collect();

        let processor = RsChangeSignatureProcessor::new(original_config.create_change_info(false));
        let mut transaction = PsiTransaction::new();
        let result = processor.run(db, &mut transaction, None).and_then(|()| {
            if transaction.has_pending_edits() {
                transaction.commit_to_db(db)?;
            }
            Ok(())
        });
        if let Err(error) = result {
            tracing::error!("failed to change the signature of the function: {error}");
        }
    }
}
