//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractFunction/RsExtractFunctionConfig.kt

use std::fmt;
use std::sync::Arc;

use rover_base::text::TextSize;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_core::resolve::impl_lookup::ImplLookup;
use rover_core::resolve::ref_::rs_reference::RsReference;
use rover_core::types::ty::{Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsFunction, RsPatBinding, RsTypeParameter};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::refactoring::function_signature::RsFunctionSignatureConfig;

/// The values the extracted function returns to the caller.
///
/// ```text
/// let (a, b) = extracted();
///      ~~~~~~ expr_text
/// type_ = (i32, i32)
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OutputVariables {
    pub expr_text: Option<String>,
    pub type_: Ty,
}

impl OutputVariables {
    pub fn new(expr_text: Option<String>, type_: Ty) -> OutputVariables {
        OutputVariables { expr_text, type_ }
    }

    pub fn direct(db: &RoverDb, expr: &PsiNode<RsExpr>) -> OutputVariables {
        todo!()
    }

    pub fn named_value(db: &RoverDb, value: &PsiNode<RsPatBinding>) -> OutputVariables {
        todo!()
    }

    pub fn tuple_named_value(db: &RoverDb, value: &[PsiNode<RsPatBinding>]) -> OutputVariables {
        todo!()
    }
}

/// How the extracted function reports its result and the control flow it extracted:
///
/// | Extracted control-flow       | Extracted type | Resulted return type       | Resulted invocation                                   |
/// |------------------------------|----------------|----------------------------|-------------------------------------------------------|
/// | None                         | stmt           | ()                         | f();                                                  |
/// | None                         | expr           | T                          | let x = f();                                          |
/// | only return/break/continue   | stmt           | bool                       | if f() return;                                        |
/// | only return/break/continue   | expr           | Option<T>                  | let x = match f() { Some(v) => v, None => return };   |
/// | only return/break with value | stmt           | Option<E>                  | if let Some(v) = f() { return v; }                    |
/// | only return/break with value | expr           | Result<T, E>               | let x = match f() { Ok(v) => v, Err(v) => return v }; |
/// | only ? operator              | stmt           | Result<(), E> / Option<()> | f()?;                                                 |
/// | only ? operator              | expr           | Result<T, E> / Option<T>   | let x = f()?;                                         |
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReturnKind {
    /// `()` or `T`.
    Value,
    /// `bool`.
    Bool,
    /// `Option<E>`.
    OptionControlFlow,
    /// `Option<T>`.
    OptionValue,
    /// `Result<T, E>`.
    Result,
    /// `Result` or `Option`.
    TryOperator,
}

#[derive(Debug, Clone)]
pub struct ControlFlow {
    /// `return`, `break`, `break 'label`, `continue`, `continue 'label` or `?`.
    pub text: String,
    /// `()` for `return;`, `i32` for `return 1;`.
    pub type_: Ty,
    pub try_operator_info: Option<TryOperatorInfo>,
}

impl ControlFlow {
    pub fn new(text: String, type_: Ty, try_operator_info: Option<TryOperatorInfo>) -> ControlFlow {
        ControlFlow {
            text,
            type_,
            try_operator_info,
        }
    }
}

/// How the extracted function wraps its value when the extracted code uses `?`.
#[derive(Clone)]
pub struct TryOperatorInfo {
    /// `Some` or `Ok`.
    pub success_variant: String,
    /// Renders the return type of the extracted function for the rendered type of its value.
    pub generate_type: Arc<dyn Fn(&str) -> String + Send + Sync>,
}

impl TryOperatorInfo {
    pub fn new(
        success_variant: String,
        generate_type: impl Fn(&str) -> String + Send + Sync + 'static,
    ) -> TryOperatorInfo {
        TryOperatorInfo {
            success_variant,
            generate_type: Arc::new(generate_type),
        }
    }
}

impl fmt::Debug for TryOperatorInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TryOperatorInfo")
            .field("success_variant", &self.success_variant)
            .finish_non_exhaustive()
    }
}

/// A parameter of the extracted function: `self` or a binding used by the extracted code.
#[derive(Debug, Clone)]
pub struct Parameter {
    pub name: String,
    /// `None` for `self`.
    pub type_: Option<Ty>,
    is_reference: bool,
    pub is_mutable: bool,
    requires_mut: bool,
    pub is_selected: bool,
    /// The name of the parameter before the user renamed it.
    original_name: String,
    type_text: String,
}

impl Parameter {
    fn new(
        db: &RoverDb,
        name: String,
        type_: Option<Ty>,
        is_reference: bool,
        is_mutable: bool,
        requires_mut: bool,
    ) -> Parameter {
        let type_text = type_
            .as_ref()
            .map(|it| it.render_insertion_safe_default(db))
            .unwrap_or_default();
        Parameter {
            original_name: name.clone(),
            name,
            type_,
            is_reference,
            is_mutable,
            requires_mut,
            is_selected: true,
            type_text,
        }
    }

    fn mut_text(&self) -> &'static str {
        if self.is_mutable && (!self.is_reference || self.requires_mut) {
            "mut "
        } else {
            ""
        }
    }

    fn reference_text(&self) -> &'static str {
        match (self.is_reference, self.is_mutable) {
            (true, true) => "&mut ",
            (true, false) => "&",
            (false, _) => "",
        }
    }

    /// The parameter as written into the inserted function, before the renames of the user.
    pub fn original_parameter_text(&self) -> String {
        if self.type_.is_some() {
            format!(
                "{}{}: {}{}",
                self.mut_text(),
                self.original_name,
                self.reference_text(),
                self.type_text
            )
        } else {
            self.original_name.clone()
        }
    }

    pub fn parameter_text(&self) -> String {
        if self.type_.is_some() {
            format!(
                "{}{}: {}{}",
                self.mut_text(),
                self.name,
                self.reference_text(),
                self.type_text
            )
        } else {
            self.name.clone()
        }
    }

    pub fn argument_text(&self) -> String {
        format!("{}{}", self.reference_text(), self.original_name)
    }

    pub fn is_self(&self) -> bool {
        self.type_.is_none()
    }

    fn direct(
        db: &RoverDb,
        value: &PsiNode<RsPatBinding>,
        required_borrowing: bool,
        required_mutable_value: bool,
    ) -> Parameter {
        todo!()
    }

    pub fn self_(name: String) -> Parameter {
        Parameter {
            original_name: name.clone(),
            name,
            type_: None,
            is_reference: false,
            is_mutable: false,
            requires_mut: false,
            is_selected: true,
            type_text: String::new(),
        }
    }

    pub fn build(
        db: &RoverDb,
        binding: &PsiNode<RsPatBinding>,
        references: &[Box<dyn RsReference>],
        is_used_after_end: bool,
        impl_lookup: &ImplLookup<'_>,
    ) -> Parameter {
        todo!()
    }
}

/// Everything needed to extract the selected code into a function.
#[derive(Debug, Clone)]
pub struct RsExtractFunctionConfig {
    pub function: PsiNode<RsFunction>,
    pub elements: Vec<PsiNode<RsNode>>,
    pub output_variables: OutputVariables,
    pub control_flow: Option<ControlFlow>,
    pub return_kind: ReturnKind,
    pub name: String,
    pub visibility_level_public: bool,
    pub is_async: bool,
    pub is_unsafe: bool,
    pub parameters: Vec<Parameter>,
}

impl RsExtractFunctionConfig {
    #[allow(clippy::too_many_arguments)]
    fn new(
        function: PsiNode<RsFunction>,
        elements: Vec<PsiNode<RsNode>>,
        output_variables: OutputVariables,
        control_flow: Option<ControlFlow>,
        return_kind: ReturnKind,
        is_async: bool,
        is_unsafe: bool,
        parameters: Vec<Parameter>,
    ) -> RsExtractFunctionConfig {
        RsExtractFunctionConfig {
            function,
            elements,
            output_variables,
            control_flow,
            return_kind,
            name: String::new(),
            visibility_level_public: false,
            is_async,
            is_unsafe,
            parameters,
        }
    }

    pub fn value_parameters(&self) -> impl Iterator<Item = &Parameter> {
        self.parameters.iter().filter(|it| !it.is_self())
    }

    fn parameters_text(&self) -> String {
        self.parameters
            .iter()
            .filter(|it| it.is_selected)
            .map(Parameter::parameter_text)
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn original_parameters_text(&self) -> String {
        self.parameters
            .iter()
            .filter(|it| it.is_selected)
            .map(Parameter::original_parameter_text)
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub fn arguments_text(&self) -> String {
        self.value_parameters()
            .filter(|it| it.is_selected)
            .map(Parameter::argument_text)
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The signature with the parameters as renamed by the user, shown in the UI.
    pub fn signature(&self, db: &RoverDb) -> String {
        self.signature_impl(db, false)
    }

    fn parameter_types(&self) -> Vec<Ty> {
        self.parameters
            .iter()
            .filter_map(|it| it.type_.clone())
            .collect()
    }

    pub fn parameters_and_return_types(&self) -> Vec<Ty> {
        let mut types = self.parameter_types();
        types.push(self.output_variables.type_.clone());
        types.extend(self.control_flow.as_ref().map(|it| it.type_.clone()));
        types
    }

    fn type_parameter_bounds(&self, db: &RoverDb) -> FxHashMap<Ty, FxHashSet<Ty>> {
        todo!()
    }

    /// The signature of the function: with the original parameter names when the function is
    /// inserted into the source code (`is_original`), with the renamed ones when it is shown
    /// in the UI.
    fn signature_impl(&self, db: &RoverDb, is_original: bool) -> String {
        todo!()
    }

    fn render_return_type(&self, db: &RoverDb) -> Option<String> {
        todo!()
    }

    pub fn function_text(&self, db: &RoverDb) -> String {
        todo!()
    }

    pub fn create(
        db: &RoverDb,
        file: &RsFileBase,
        start: TextSize,
        end: TextSize,
    ) -> Option<RsExtractFunctionConfig> {
        todo!()
    }

    fn do_create(
        db: &RoverDb,
        file: &RsFileBase,
        start: TextSize,
        end: TextSize,
    ) -> Option<RsExtractFunctionConfig> {
        todo!()
    }

    fn extract_control_flow(
        db: &RoverDb,
        extracted_elements: &[PsiNode<RsNode>],
    ) -> Option<ControlFlow> {
        todo!()
    }

    fn create_try_operator_info(
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        type_: &Ty,
    ) -> Option<TryOperatorInfo> {
        todo!()
    }

    fn determine_return_kind(
        return_value: Option<&OutputVariables>,
        control_flow: Option<&ControlFlow>,
    ) -> ReturnKind {
        todo!()
    }
}

impl RsFunctionSignatureConfig for RsExtractFunctionConfig {
    fn function(&self) -> &PsiNode<RsFunction> {
        &self.function
    }

    fn type_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeParameter>> {
        todo!()
    }
}

pub trait RsExtractFunctionConfigExt {
    /// The type and, recursively, its type arguments.
    fn types(&self, db: &RoverDb) -> FxHashSet<Ty>;

    /// The types the type depends on through the trait bounds of `bound_map`, transitively.
    fn depend_types(&self, bound_map: &FxHashMap<Ty, FxHashSet<Ty>>) -> FxHashSet<Ty>;
}

impl RsExtractFunctionConfigExt for Ty {
    fn types(&self, db: &RoverDb) -> FxHashSet<Ty> {
        todo!()
    }

    fn depend_types(&self, bound_map: &FxHashMap<Ty, FxHashSet<Ty>>) -> FxHashSet<Ty> {
        todo!()
    }
}

fn unit_if_never(ty: Ty) -> Ty {
    if matches!(ty.kind(), TyKind::Never) {
        Ty::unit()
    } else {
        ty
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ControlFlowElements {
    pub control_flow_owner: Option<PsiNode<RsNode>>,
    pub control_flow_elements: Vec<PsiNode<RsNode>>,
}

/// The `return`, `break`, `continue` and `?` expressions of `extracted_elements` that leave
/// them, together with their common owner. `None` if they have different owners.
pub fn find_control_flow_elements(
    db: &RoverDb,
    extracted_elements: &[PsiNode<RsNode>],
) -> Option<ControlFlowElements> {
    todo!()
}

fn control_flow_elements(db: &RoverDb, element: &PsiNode<RsNode>) -> Vec<PsiNode<RsNode>> {
    todo!()
}

/// The element a control flow expression transfers control out of:
///
/// - `fn func() { return; }`: the `RsFunction`
/// - `|| { return; }`: the `RsLambdaExpr`
/// - `loop { break; }`: the loop
/// - `'label: { break 'label; }`: the `RsBlockExpr`
fn find_control_flow_owner(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<PsiNode<RsNode>> {
    todo!()
}
