//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/changeSignature/RsChangeSignatureConfig.kt

use rover_core::macros::rs_expanded_element::RsExpandedElement;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode};
use rover_core::psi::ext::{
    RsAbstractableExt, RsAbstractableOwner, RsFunctionExt, RsGenericDeclarationExt,
    RsNamedElement, RsUnsafetyOwner, RsVisibilityOwner,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ExtensionsRsTypeReferenceExt;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsExpr, RsFunction, RsPat, RsTypeParameter, RsTypeReference, RsVis,
};

use crate::refactoring::RsFunctionSignatureConfig;

/// The description of a change of a function signature passed to the change signature
/// processor: holds the [`RsChangeFunctionSignatureConfig`] to apply.
#[derive(Debug, Clone)]
pub struct RsSignatureChangeInfo {
    pub config: RsChangeFunctionSignatureConfig,
    /// Whether to change the declaration of the function; when `false`, only the usages are
    /// updated, the declaration has been edited already (suggested refactoring).
    pub change_signature: bool,
}

impl RsSignatureChangeInfo {
    pub fn new(
        config: RsChangeFunctionSignatureConfig,
        change_signature: bool,
    ) -> RsSignatureChangeInfo {
        RsSignatureChangeInfo {
            config,
            change_signature,
        }
    }

    pub fn new_parameters(&self) -> &[Parameter] {
        &[]
    }

    pub fn is_parameter_set_or_order_changed(&self) -> bool {
        self.config.parameter_set_or_order_changed()
    }

    pub fn is_parameter_types_changed(&self) -> bool {
        false
    }

    pub fn is_parameter_names_changed(&self) -> bool {
        false
    }

    pub fn is_generate_delegate(&self) -> bool {
        false
    }

    pub fn is_return_type_changed(&self, db: &RoverDb) -> bool {
        let original = self
            .config
            .function
            .ret_type(db)
            .and_then(|ret_type| ret_type.type_reference(db))
            .map(|type_reference| type_reference.text(db));
        self.config
            .return_type_display
            .as_ref()
            .map(|type_reference| type_reference.text(db))
            == original
    }

    pub fn new_name(&self) -> &str {
        &self.config.name
    }

    pub fn is_name_changed(&self) -> bool {
        self.config.name_changed()
    }

    pub fn method(&self) -> &PsiNode<RsFunction> {
        &self.config.function
    }
}

/// A type reference or an expression entered by the user: distinguishes empty, invalid and
/// valid input.
#[derive(Debug, Clone)]
pub enum ParameterProperty<N: AstNode> {
    Empty,
    Invalid(String),
    Valid(PsiNode<N>),
}

impl<N: AstNode> ParameterProperty<N> {
    pub fn from_item(item: Option<PsiNode<N>>) -> ParameterProperty<N> {
        match item {
            None => ParameterProperty::Empty,
            Some(item) => ParameterProperty::Valid(item),
        }
    }

    pub fn from_text(item: Option<PsiNode<N>>, text: &str) -> ParameterProperty<N> {
        match item {
            _ if text.trim().is_empty() => ParameterProperty::Empty,
            None => ParameterProperty::Invalid(text.to_owned()),
            Some(item) => ParameterProperty::Valid(item),
        }
    }

    pub fn text(&self, db: &RoverDb) -> String {
        match self {
            ParameterProperty::Empty => String::new(),
            ParameterProperty::Invalid(text) => text.clone(),
            ParameterProperty::Valid(item) => item.text(db),
        }
    }

    pub fn item(&self) -> Option<&PsiNode<N>> {
        match self {
            ParameterProperty::Valid(item) => Some(item),
            ParameterProperty::Empty | ParameterProperty::Invalid(_) => None,
        }
    }
}

/// A parameter of the changed signature.
#[derive(Debug, Clone)]
pub struct Parameter {
    pub factory: RsPsiFactory,
    pub pat_text: String,
    pub type_: ParameterProperty<RsTypeReference>,
    /// The index of the parameter in the original signature, `None` for new parameters.
    pub index: Option<usize>,
    /// The argument passed at the call sites for a new parameter.
    pub default_value: ParameterProperty<RsExpr>,
}

impl Parameter {
    pub fn new(
        factory: RsPsiFactory,
        pat_text: String,
        type_: ParameterProperty<RsTypeReference>,
        index: Option<usize>,
        default_value: ParameterProperty<RsExpr>,
    ) -> Parameter {
        Parameter {
            factory,
            pat_text,
            type_,
            index,
            default_value,
        }
    }

    /// The type of the parameter, `()` if it is not valid.
    pub fn type_reference(&self) -> PsiNode<RsTypeReference> {
        self.parse_type_reference()
            .unwrap_or_else(|| PsiNode::new(self.factory.create_type("()")))
    }

    pub fn parse_type_reference(&self) -> Option<PsiNode<RsTypeReference>> {
        self.type_.item().cloned()
    }

    fn parse_pat(&self) -> Option<RsPat> {
        self.factory.try_create_pat(&self.pat_text)
    }

    pub fn has_valid_pattern(&self, db: &RoverDb) -> bool {
        if self.parse_pat().is_none() {
            return false;
        }
        let Some(type_reference) = self.type_reference().try_syntax_node(db) else {
            return false;
        };
        self.factory
            .try_create_value_parameter(&self.pat_text, &type_reference, false, true, None)
            .is_some()
    }

    /// The pattern of the parameter, `_` if it is not valid.
    pub fn pat(&self) -> RsPat {
        self.parse_pat()
            .unwrap_or_else(|| self.factory.create_pat("_"))
    }
}

/// The properties of a function (name, return type, parameters, ...) as edited by the user.
///
/// The refactoring compares the original function with the modified config and performs the
/// necessary adjustments.
#[derive(Debug, Clone)]
pub struct RsChangeFunctionSignatureConfig {
    pub function: PsiNode<RsFunction>,
    pub name: String,
    pub original_parameters: Vec<Parameter>,
    pub return_type_display: Option<PsiNode<RsTypeReference>>,
    pub visibility: Option<PsiNode<RsVis>>,
    pub is_async: bool,
    pub is_unsafe: bool,
    pub additional_types_to_import: Vec<Ty>,
    pub parameters: Vec<Parameter>,
    original_name: String,
}

impl RsChangeFunctionSignatureConfig {
    pub fn create(db: &RoverDb, function: &PsiNode<RsFunction>) -> RsChangeFunctionSignatureConfig {
        let factory = RsPsiFactory::new();
        let parameters: Vec<Parameter> = function
            .raw_value_parameters(db)
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                let pat_text = parameter
                    .syntax_node(db)
                    .pat()
                    .map_or_else(|| "_".to_owned(), |pat| pat.syntax().text().to_string());
                // The element has to be copied, otherwise suggested refactoring API
                // would revert the PSI item to its previous state
                let type_copy = parameter.type_reference(db).map(|type_reference| {
                    let copy = PsiNode::new(type_reference.syntax_node(db).clone_subtree());
                    let context = type_reference
                        .parent(db)
                        .and_then(|parent| parent.context(db))
                        .and_then(AnyRsElement::from_psi_node);
                    if let Some(context) = context {
                        copy.set_context(db, &context);
                    }
                    copy
                });
                Parameter::new(
                    factory,
                    pat_text,
                    ParameterProperty::from_item(type_copy),
                    Some(index),
                    ParameterProperty::Empty,
                )
            })
            .collect();
        RsChangeFunctionSignatureConfig {
            function: function.clone(),
            name: function.name(db).map(String::from).unwrap_or_default(),
            original_parameters: parameters.clone(),
            return_type_display: function
                .ret_type(db)
                .and_then(|ret_type| ret_type.type_reference(db)),
            visibility: function.vis(db),
            is_async: function.is_async(db),
            is_unsafe: function.is_unsafe(db),
            additional_types_to_import: Vec::new(),
            parameters,
            original_name: function.name(db).map(String::from).unwrap_or_default(),
        }
    }

    /// The return type, `()` if there is none.
    pub fn return_type_reference(&self) -> PsiNode<RsTypeReference> {
        self.return_type_display
            .clone()
            .unwrap_or_else(|| PsiNode::new(RsPsiFactory::new().create_type("()")))
    }

    pub fn allows_visibility_change(&self, db: &RoverDb) -> bool {
        let owner = self.function.owner(db);
        !(matches!(owner, RsAbstractableOwner::Trait(_)) || owner.is_trait_impl())
    }

    pub fn return_type(&self, db: &RoverDb) -> Ty {
        self.return_type_display
            .as_ref()
            .map_or_else(Ty::unit, |type_reference| type_reference.raw_type(db))
    }

    fn parameters_text(&self, db: &RoverDb) -> String {
        let self_text = self
            .function
            .self_parameter(db)
            .map(|self_parameter| self_parameter.text(db));
        let parameters = self.parameters.iter().map(|parameter| {
            format!(
                "{}: {}",
                parameter.pat().syntax().text(),
                parameter.type_reference().text(db)
            )
        });
        self_text
            .into_iter()
            .chain(parameters)
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The text of the new signature, e.g. `pub async fn foo<T>(a: T) -> i32 where T: Copy`.
    pub fn signature(&self, db: &RoverDb) -> String {
        let mut result = String::new();
        if let Some(visibility) = &self.visibility {
            result.push_str(&visibility.text(db));
            result.push(' ');
        }
        if self.is_async {
            result.push_str("async ");
        }
        if self.is_unsafe {
            result.push_str("unsafe ");
        }
        result.push_str(&format!(
            "fn {}{}({})",
            self.name,
            self.type_parameters_text(db),
            self.parameters_text(db)
        ));
        if !self.return_type(db).is_unit() {
            result.push_str(&format!(" -> {}", self.return_type_reference().text(db)));
        }
        result.push_str(&self.where_clauses_text(db));
        result
    }

    pub fn create_change_info(self, change_signature: bool) -> RsSignatureChangeInfo {
        RsSignatureChangeInfo::new(self, change_signature)
    }

    pub fn name_changed(&self) -> bool {
        self.name != self.original_name
    }

    pub fn parameter_set_or_order_changed(&self) -> bool {
        self.parameters.len() != self.original_parameters.len()
            || self
                .parameters
                .iter()
                .enumerate()
                .any(|(index, parameter)| parameter.index != Some(index))
    }
}

impl RsFunctionSignatureConfig for RsChangeFunctionSignatureConfig {
    fn function(&self) -> &PsiNode<RsFunction> {
        &self.function
    }

    fn type_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeParameter>> {
        self.function.type_parameters(db)
    }
}
