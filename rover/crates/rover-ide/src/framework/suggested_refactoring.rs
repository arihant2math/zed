//! Suggested refactorings (rename / change signature offered after an in-place edit of a
//! declaration), IntelliJ's `com.intellij.refactoring.suggested` API.

use std::any::Any;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rover_base::text::TextRange;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rustc_hash::FxHashMap;

use crate::framework::editor::RangeMarker;

/// The identity of a signature parameter, stable across edits of the declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ParameterId(u64);

impl ParameterId {
    /// A new identity, distinct from all others.
    pub fn fresh() -> ParameterId {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        ParameterId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Language-specific data of a [`Signature`].
pub trait SignatureAdditionalData: fmt::Debug + Send + Sync {
    fn as_any(&self) -> &dyn Any;

    fn eq_dyn(&self, other: &dyn SignatureAdditionalData) -> bool;
}

/// Language-specific data of a [`Parameter`].
pub trait ParameterAdditionalData: fmt::Debug + Send + Sync {
    fn as_any(&self) -> &dyn Any;

    fn eq_dyn(&self, other: &dyn ParameterAdditionalData) -> bool;
}

fn additional_data_eq<T: ?Sized>(
    a: &Option<Arc<T>>,
    b: &Option<Arc<T>>,
    eq: impl FnOnce(&T, &T) -> bool,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => eq(a, b),
        _ => false,
    }
}

#[derive(Debug, Clone)]
pub struct Parameter {
    pub id: ParameterId,
    pub name: String,
    pub type_: String,
    pub additional_data: Option<Arc<dyn ParameterAdditionalData>>,
}

impl PartialEq for Parameter {
    fn eq(&self, other: &Parameter) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.type_ == other.type_
            && additional_data_eq(&self.additional_data, &other.additional_data, |a, b| {
                a.eq_dyn(b)
            })
    }
}

/// A declaration signature: its name, type, and parameters.
#[derive(Debug, Clone)]
pub struct Signature {
    pub name: String,
    pub type_: Option<String>,
    pub parameters: Vec<Parameter>,
    pub additional_data: Option<Arc<dyn SignatureAdditionalData>>,
}

impl Signature {
    /// Returns `None` if two parameters have the same name.
    pub fn create(
        name: String,
        type_: Option<String>,
        parameters: Vec<Parameter>,
        additional_data: Option<Arc<dyn SignatureAdditionalData>>,
    ) -> Option<Signature> {
        todo!()
    }

    pub fn parameter_by_id(&self, id: ParameterId) -> Option<&Parameter> {
        self.parameters.iter().find(|it| it.id == id)
    }

    pub fn parameter_by_name(&self, name: &str) -> Option<&Parameter> {
        self.parameters.iter().find(|it| it.name == name)
    }

    pub fn parameter_index(&self, parameter: &Parameter) -> usize {
        todo!()
    }
}

impl PartialEq for Signature {
    fn eq(&self, other: &Signature) -> bool {
        self.name == other.name
            && self.type_ == other.type_
            && additional_data_eq(&self.additional_data, &other.additional_data, |a, b| {
                a.eq_dyn(b)
            })
            && self.parameters == other.parameters
    }
}

/// The language support of suggested refactorings.
pub trait SuggestedRefactoringSupport: Send + Sync {
    /// Whether `element` is a declaration (or a part of it) whose edits are tracked.
    fn is_anchor(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool;

    fn signature_range(&self, db: &RoverDb, anchor: &PsiNode<RsNode>) -> Option<TextRange>;

    fn imports_range(&self, db: &RoverDb, file: &RsFileBase) -> Option<TextRange>;

    fn name_range(&self, db: &RoverDb, anchor: &PsiNode<RsNode>) -> Option<TextRange>;

    fn has_syntax_error(&self, db: &RoverDb, anchor: &PsiNode<RsNode>) -> bool {
        todo!()
    }

    fn is_identifier_start(&self, c: char) -> bool;

    fn is_identifier_part(&self, c: char) -> bool;

    fn state_changes(&self) -> Box<dyn SuggestedRefactoringStateChanges>;

    fn availability(&self) -> Box<dyn SuggestedRefactoringAvailability>;

    fn execution(&self) -> Box<dyn SuggestedRefactoringExecution>;
}

/// The anchor at `offset` of `file`: the innermost element around it accepted by
/// [`SuggestedRefactoringSupport::is_anchor`].
pub fn anchor_by_offset(
    support: &dyn SuggestedRefactoringSupport,
    db: &RoverDb,
    file: &RsFileBase,
    offset: rover_base::text::TextSize,
) -> Option<PsiNode<RsNode>> {
    todo!()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorLevel {
    NoErrors,
    SyntaxError,
    Inconsistent,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParameterMarker {
    pub range_marker: RangeMarker,
    pub parameter_id: ParameterId,
}

/// The state of a declaration being edited: its signature before the edits and now.
#[derive(Clone)]
pub struct SuggestedRefactoringState {
    pub anchor: PsiNode<RsNode>,
    pub refactoring_support: Arc<dyn SuggestedRefactoringSupport>,
    pub error_level: ErrorLevel,
    pub old_declaration_text: String,
    pub old_imports_text: Option<String>,
    pub old_signature: Signature,
    pub new_signature: Signature,
    pub parameter_markers: Vec<ParameterMarker>,
    /// The last known name of each parameter that disappeared from the signature, to its id.
    pub disappeared_parameters: FxHashMap<String, ParameterId>,
}

impl SuggestedRefactoringState {
    pub fn declaration(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        self.refactoring_support
            .state_changes()
            .find_declaration(db, &self.anchor)
    }

    pub fn with_anchor(&self, anchor: PsiNode<RsNode>) -> SuggestedRefactoringState {
        SuggestedRefactoringState {
            anchor,
            ..self.clone()
        }
    }

    pub fn with_error_level(&self, error_level: ErrorLevel) -> SuggestedRefactoringState {
        SuggestedRefactoringState {
            error_level,
            ..self.clone()
        }
    }

    pub fn with_old_signature(&self, old_signature: Signature) -> SuggestedRefactoringState {
        SuggestedRefactoringState {
            old_signature,
            ..self.clone()
        }
    }

    pub fn with_new_signature(&self, new_signature: Signature) -> SuggestedRefactoringState {
        SuggestedRefactoringState {
            new_signature,
            ..self.clone()
        }
    }

    pub fn with_parameter_markers(
        &self,
        parameter_markers: Vec<ParameterMarker>,
    ) -> SuggestedRefactoringState {
        SuggestedRefactoringState {
            parameter_markers,
            ..self.clone()
        }
    }

    pub fn with_disappeared_parameters(
        &self,
        disappeared_parameters: FxHashMap<String, ParameterId>,
    ) -> SuggestedRefactoringState {
        SuggestedRefactoringState {
            disappeared_parameters,
            ..self.clone()
        }
    }

    /// The declaration as it was before the edits, in a copy of the file with the old
    /// declaration (and imports) text restored.
    pub fn restored_declaration_copy(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        todo!()
    }
}

/// A refactoring detected for a [`SuggestedRefactoringState`].
#[derive(Debug, Clone)]
pub enum SuggestedRefactoringData {
    Rename(SuggestedRenameData),
    ChangeSignature(SuggestedChangeSignatureData),
}

impl SuggestedRefactoringData {
    pub fn declaration(&self) -> &PsiNode<RsNode> {
        match self {
            SuggestedRefactoringData::Rename(data) => &data.declaration,
            SuggestedRefactoringData::ChangeSignature(data) => &data.declaration,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SuggestedRenameData {
    pub declaration: PsiNode<RsNode>,
    pub old_name: String,
}

#[derive(Debug, Clone)]
pub struct SuggestedChangeSignatureData {
    pub anchor: PsiNode<RsNode>,
    pub declaration: PsiNode<RsNode>,
    pub old_signature: Signature,
    pub new_signature: Signature,
    pub name_of_stuff_to_update: String,
    pub old_declaration_text: String,
    pub old_imports_text: Option<String>,
}

impl SuggestedChangeSignatureData {
    pub fn create(
        db: &RoverDb,
        state: &SuggestedRefactoringState,
        name_of_stuff_to_update: String,
    ) -> Option<SuggestedChangeSignatureData> {
        Some(SuggestedChangeSignatureData {
            anchor: state.anchor.clone(),
            declaration: state.declaration(db)?,
            old_signature: state.old_signature.clone(),
            new_signature: state.new_signature.clone(),
            name_of_stuff_to_update,
            old_declaration_text: state.old_declaration_text.clone(),
            old_imports_text: state.old_imports_text.clone(),
        })
    }
}

/// Decides which refactoring (if any) is suggested for the edits of a declaration.
pub trait SuggestedRefactoringAvailability: Send + Sync {
    fn refactoring_support(&self) -> &dyn SuggestedRefactoringSupport;

    fn should_suppress_refactoring_for_declaration(
        &self,
        _db: &RoverDb,
        _state: &SuggestedRefactoringState,
    ) -> bool {
        false
    }

    fn refine_signatures_with_resolve(
        &self,
        _db: &RoverDb,
        state: SuggestedRefactoringState,
    ) -> SuggestedRefactoringState {
        state
    }

    fn is_available(&self, _db: &RoverDb, _state: &SuggestedRefactoringState) -> bool {
        true
    }

    fn detect_available_refactoring(
        &self,
        db: &RoverDb,
        state: &SuggestedRefactoringState,
    ) -> Option<SuggestedRefactoringData>;

    fn has_parameter_added_removed_or_reordered(
        &self,
        old_signature: &Signature,
        new_signature: &Signature,
    ) -> bool {
        old_signature.parameters.len() != new_signature.parameters.len()
            || old_signature
                .parameters
                .iter()
                .zip(&new_signature.parameters)
                .any(|(old_param, new_param)| old_param.id != new_param.id)
    }

    fn has_type_changes(&self, old_signature: &Signature, new_signature: &Signature) -> bool {
        debug_assert_eq!(
            old_signature.parameters.len(),
            new_signature.parameters.len()
        );
        old_signature.type_ != new_signature.type_
            || old_signature
                .parameters
                .iter()
                .zip(&new_signature.parameters)
                .any(|(old_param, new_param)| self.has_parameter_type_changes(old_param, new_param))
    }

    fn has_parameter_type_changes(&self, old_param: &Parameter, new_param: &Parameter) -> bool {
        old_param.type_ != new_param.type_
    }
}

/// A value for a parameter added by a change signature refactoring.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewParameterValue {
    None,
    Expression(PsiNode<RsNode>),
    AnyVariable,
}

/// Performs the suggested change signature refactoring.
pub trait SuggestedRefactoringExecution: Send + Sync {
    fn refactoring_support(&self) -> &dyn SuggestedRefactoringSupport;

    /// Prepares the refactoring while the declaration is still in its original state.
    fn prepare_change_signature(
        &self,
        db: &RoverDb,
        data: &SuggestedChangeSignatureData,
    ) -> Option<Box<dyn Any>>;

    fn perform_change_signature(
        &self,
        db: &RoverDb,
        data: &SuggestedChangeSignatureData,
        new_parameter_values: &[NewParameterValue],
        prepared_data: Option<&dyn Any>,
    );
}

/// Tracks the signature of a declaration while it is being edited.
pub trait SuggestedRefactoringStateChanges: Send + Sync {
    fn refactoring_support(&self) -> &dyn SuggestedRefactoringSupport;

    fn signature(
        &self,
        db: &RoverDb,
        anchor: &PsiNode<RsNode>,
        prev_state: Option<&SuggestedRefactoringState>,
    ) -> Option<Signature>;

    /// The ranges which identify the parameters of the signature across edits, one per parameter.
    fn parameter_marker_ranges(
        &self,
        db: &RoverDb,
        anchor: &PsiNode<RsNode>,
    ) -> Vec<Option<TextRange>>;

    fn find_declaration(&self, _db: &RoverDb, anchor: &PsiNode<RsNode>) -> Option<PsiNode<RsNode>> {
        Some(anchor.clone())
    }

    fn update_state(
        &self,
        db: &RoverDb,
        state: &SuggestedRefactoringState,
        anchor: &PsiNode<RsNode>,
    ) -> SuggestedRefactoringState {
        todo!()
    }

    fn match_parameters_with_prev_state(
        &self,
        db: &RoverDb,
        signature: &Signature,
        new_declaration: &PsiNode<RsNode>,
        prev_state: &SuggestedRefactoringState,
    ) -> Signature {
        todo!()
    }

    fn guess_parameter_id_by_markers(
        &self,
        marker_range: TextRange,
        prev_state: &SuggestedRefactoringState,
    ) -> Option<ParameterId> {
        prev_state
            .parameter_markers
            .iter()
            .find(|it| it.range_marker.range() == Some(marker_range))
            .map(|it| it.parameter_id)
    }

    fn parameter_markers(
        &self,
        db: &RoverDb,
        declaration: &PsiNode<RsNode>,
        signature: &Signature,
    ) -> Vec<ParameterMarker> {
        todo!()
    }
}

/// How a fragment of a signature presentation differs from the other signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Effect {
    None,
    Modified,
    Added,
    Removed,
    Moved,
}

/// A fragment of the presentation of a signature in the change signature popup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextFragment {
    Leaf {
        text: String,
        effect: Effect,
        connection_id: Option<ParameterId>,
    },
    Group {
        children: Vec<TextFragment>,
        effect: Effect,
        connection_id: Option<ParameterId>,
    },
    LineBreak {
        space_in_horizontal_mode: String,
        indent_after: bool,
    },
}

impl TextFragment {
    pub fn leaf(text: impl Into<String>) -> TextFragment {
        TextFragment::Leaf {
            text: text.into(),
            effect: Effect::None,
            connection_id: None,
        }
    }
}

/// Builds the presentation of one of the two signatures compared in the change signature popup.
pub trait SignaturePresentationBuilder {
    fn signature(&self) -> &Signature;

    fn other_signature(&self) -> &Signature;

    fn is_old_signature(&self) -> bool;

    fn fragments(&self) -> &[TextFragment];

    fn fragments_mut(&mut self) -> &mut Vec<TextFragment>;

    fn build_presentation(&mut self);

    fn result(&self) -> &[TextFragment] {
        self.fragments()
    }

    fn effect(&self, value: &str, other_value: Option<&str>) -> Effect {
        match other_value {
            None | Some("") if self.is_old_signature() => Effect::Removed,
            None | Some("") => Effect::Added,
            Some(other_value) if other_value != value => Effect::Modified,
            Some(_) => Effect::None,
        }
    }

    fn leaf(&self, value: &str, other_value: Option<&str>) -> TextFragment {
        TextFragment::Leaf {
            text: value.to_owned(),
            effect: self.effect(value, other_value),
            connection_id: None,
        }
    }

    fn build_parameter_list(
        &mut self,
        prefix: &str,
        suffix: &str,
        parameters: &[Parameter],
        parameter_builder: &mut dyn FnMut(&mut Vec<TextFragment>, &Parameter, Option<&Parameter>),
    ) {
        todo!()
    }
}
