//! Suggested refactorings (rename / change signature offered after an in-place edit of a
//! declaration), IntelliJ's `com.intellij.refactoring.suggested` API.

use std::any::Any;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::SyntaxNode;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::framework::action::find_element_at;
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
        let mut names = FxHashSet::default();
        if !parameters.iter().all(|it| names.insert(it.name.as_str())) {
            return None;
        }
        Some(Signature {
            name,
            type_,
            parameters,
            additional_data,
        })
    }

    pub fn parameter_by_id(&self, id: ParameterId) -> Option<&Parameter> {
        self.parameters.iter().find(|it| it.id == id)
    }

    pub fn parameter_by_name(&self, name: &str) -> Option<&Parameter> {
        self.parameters.iter().find(|it| it.name == name)
    }

    pub fn parameter_index(&self, parameter: &Parameter) -> usize {
        self.parameters
            .iter()
            .position(|it| it == parameter)
            .expect("the parameter belongs to the signature")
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
        let Some(signature_range) = self.signature_range(db, anchor) else {
            return true;
        };
        has_error_element_in_range(&root(&anchor.syntax(db)), signature_range)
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
    offset: TextSize,
) -> Option<PsiNode<RsNode>> {
    find_element_at(&file.syntax(db), offset)?
        .parent_ancestors()
        .map(|node| PsiNode::new(RsNode::from(node)))
        .find(|element| support.is_anchor(db, element))
}

fn root(node: &SyntaxNode) -> SyntaxNode {
    node.ancestors().last().unwrap_or_else(|| node.clone())
}

/// IntelliJ's `PsiFile.hasErrorElementInRange`: whether an error element overlaps `range`,
/// contains it or is an empty error element inside it.
pub fn has_error_element_in_range(root: &SyntaxNode, range: TextRange) -> bool {
    root.descendants()
        .filter(|node| node.kind() == SyntaxKind::ERROR.raw())
        .any(|node| {
            let error_range = node.text_range();
            if error_range.is_empty() {
                range.contains_inclusive(error_range.start())
            } else {
                error_range.intersects_strict(range) || error_range.contains_range(range)
            }
        })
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
        assert!(
            self.error_level != ErrorLevel::Inconsistent,
            "restored_declaration_copy() should not be invoked for inconsistent state"
        );
        let declaration = self.declaration(db)?;
        if declaration != self.anchor {
            return Some(declaration);
        }

        let support = &*self.refactoring_support;
        let file = RsFileBase::from_root(&root(&self.anchor.syntax(db)))?;
        let signature_range = support.signature_range(db, &self.anchor)?;
        let imports_range = support.imports_range(db, &file);
        if let Some(imports_range) = imports_range
            && !imports_range.is_empty()
        {
            assert!(imports_range.end() < signature_range.start());
        }

        let mut edit = TextEdit::builder();
        edit.replace(signature_range, self.old_declaration_text.clone());
        let mut original_signature_start = signature_range.start();
        if let (Some(imports_range), Some(old_imports_text)) =
            (imports_range, &self.old_imports_text)
        {
            edit.replace(imports_range, old_imports_text.clone());
            original_signature_start =
                original_signature_start - imports_range.len() + TextSize::of(old_imports_text);
        }
        let edit = edit.finish().ok()?;
        let file_copy = match &file {
            RsFileBase::File(file) => file.copy_with_edit(db, edit)?,
            _ => {
                let text = edit.try_apply(&file.syntax(db).text().to_string()).ok()?;
                RsPsiFactory.create_file(&text)
            }
        };
        anchor_by_offset(
            support,
            db,
            &RsFileBase::File(file_copy),
            original_signature_start,
        )
    }
}

/// A refactoring detected for a [`SuggestedRefactoringState`].
#[allow(clippy::large_enum_variant)]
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
        let Some(new_signature) = self.signature(db, anchor, Some(state)) else {
            return state.with_error_level(ErrorLevel::SyntaxError);
        };

        let ids_present: FxHashSet<ParameterId> =
            new_signature.parameters.iter().map(|it| it.id).collect();
        let mut disappeared_parameters: FxHashMap<String, ParameterId> = state
            .disappeared_parameters
            .iter()
            .filter(|(_, id)| !ids_present.contains(id))
            .map(|(name, id)| (name.clone(), *id))
            .collect();
        for parameter in &state.new_signature.parameters {
            if !ids_present.contains(&parameter.id)
                && state.old_signature.parameter_by_id(parameter.id).is_some()
            {
                disappeared_parameters.insert(parameter.name.clone(), parameter.id);
            }
        }

        let mut parameter_markers = self.parameter_markers(db, anchor, &new_signature);
        let syntax_error = self.refactoring_support().has_syntax_error(db, anchor);
        if syntax_error {
            // When there is a syntax error inside the signature, some parameters can be temporarily
            // not parsed as parameters: their markers are kept to match them later.
            parameter_markers.extend(
                state
                    .parameter_markers
                    .iter()
                    .filter(|marker| {
                        marker.range_marker.is_valid()
                            && new_signature.parameter_by_id(marker.parameter_id).is_none()
                    })
                    .cloned(),
            );
        }

        let error_level = if syntax_error {
            ErrorLevel::SyntaxError
        } else {
            ErrorLevel::NoErrors
        };
        SuggestedRefactoringState {
            anchor: anchor.clone(),
            new_signature,
            error_level,
            parameter_markers,
            disappeared_parameters,
            ..state.clone()
        }
    }

    fn match_parameters_with_prev_state(
        &self,
        db: &RoverDb,
        signature: &Signature,
        new_declaration: &PsiNode<RsNode>,
        prev_state: &SuggestedRefactoringState,
    ) -> Signature {
        // First match all parameters by names (in `prev_state` or in the history of changes).
        let mut ids: Vec<Option<ParameterId>> = signature
            .parameters
            .iter()
            .map(|parameter| {
                prev_state
                    .new_signature
                    .parameter_by_name(&parameter.name)
                    .map(|it| it.id)
                    .or_else(|| {
                        prev_state
                            .disappeared_parameters
                            .get(&parameter.name)
                            .copied()
                    })
            })
            .collect();

        // Now match those that could not be matched by name via marker ranges.
        let marker_ranges = self.parameter_marker_ranges(db, new_declaration);
        for index in 0..signature.parameters.len() {
            if ids[index].is_some() {
                continue;
            }
            let Some(Some(marker_range)) = marker_ranges.get(index) else {
                continue;
            };
            if let Some(id) = self.guess_parameter_id_by_markers(*marker_range, prev_state)
                && !ids.contains(&Some(id))
            {
                ids[index] = Some(id);
            }
        }

        let parameters = signature
            .parameters
            .iter()
            .zip(ids)
            .map(|(parameter, id)| Parameter {
                id: id.unwrap_or_else(ParameterId::fresh),
                ..parameter.clone()
            })
            .collect();
        Signature::create(
            signature.name.clone(),
            signature.type_.clone(),
            parameters,
            signature.additional_data.clone(),
        )
        .expect("the parameter names are unique")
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
        let marker_ranges = self.parameter_marker_ranges(db, declaration);
        assert_eq!(marker_ranges.len(), signature.parameters.len());
        marker_ranges
            .into_iter()
            .zip(&signature.parameters)
            .filter_map(|(range, parameter)| {
                Some(ParameterMarker {
                    range_marker: RangeMarker::new(range?),
                    parameter_id: parameter.id,
                })
            })
            .collect()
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

/// Appends the fragments of a parameter, given its counterpart in the other signature.
type ParameterBuilder<'a> = dyn FnMut(&mut Vec<TextFragment>, &Parameter, Option<&Parameter>) + 'a;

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
        parameter_builder: &mut ParameterBuilder<'_>,
    ) {
        let is_old_signature = self.is_old_signature();
        let mut fragments = vec![TextFragment::leaf(prefix)];
        if !parameters.is_empty() {
            fragments.push(TextFragment::LineBreak {
                space_in_horizontal_mode: String::new(),
                indent_after: true,
            });
        }

        for (index, parameter) in parameters.iter().enumerate() {
            if index > 0 {
                fragments.push(TextFragment::leaf(","));
                fragments.push(TextFragment::LineBreak {
                    space_in_horizontal_mode: " ".to_owned(),
                    indent_after: true,
                });
            }

            let corresponding_parameter = self.other_signature().parameter_by_id(parameter.id);
            let effect = match (corresponding_parameter, is_old_signature) {
                (Some(_), _) => Effect::None,
                (None, true) => Effect::Removed,
                (None, false) => Effect::Added,
            };
            let mut children = Vec::new();
            parameter_builder(&mut children, parameter, corresponding_parameter);
            fragments.push(TextFragment::Group {
                children,
                effect,
                connection_id: corresponding_parameter.map(|it| it.id),
            });
        }

        fragments.push(TextFragment::LineBreak {
            space_in_horizontal_mode: String::new(),
            indent_after: false,
        });
        fragments.push(TextFragment::leaf(suffix));
        self.fragments_mut().extend(fragments);
    }
}
