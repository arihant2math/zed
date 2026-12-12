//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractFunction/RsExtractFunctionConfig.kt

use std::fmt;
use std::sync::Arc;

use rover_base::text::TextSize;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::{
    AnyRsFunctionOrLambda, AnyRsLabelReferenceOwner, AnyRsLooplikeExpr, RsAbstractableExt,
    RsBlockExprExt, RsElementExt, RsExprRsUnaryExprExt, RsFieldLookupExt, RsFunctionExt,
    RsGenericDeclarationExt, RsLabelReferenceOwner, RsLambdaExprExt, RsMethodOrPathExt,
    RsNameIdentifierOwner, RsPatBindingExt, RsReferenceElement, RsReferenceElementBase,
    RsStmtRsExprStmtExt, RsTypeDeclarationElement, RsTypeParameterExt, RsUnsafetyOwner,
    UnaryOperator,
};
use rover_core::psi::rs_file::RsFileBase;
use rover_core::resolve::impl_lookup::ImplLookup;
use rover_core::resolve::known_items::KnownItemsRsElementExt;
use rover_core::resolve::ref_::rs_reference::RsReference;
use rover_core::types::ty::{Ty, TyKind, TyTuple};
use rover_core::types::{
    ExtensionsRsExprExt, ExtensionsRsPatBindingExt, ExtensionsRsTypeReferenceExt,
};
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlockExpr, RsExpr, RsExprStmt, RsFieldLookup, RsFunction, RsLambdaExpr, RsPatBinding,
    RsTypeParameter, RsUnaryExpr, RsValueArgumentList,
};
use rover_syntax::red::{Direction, SyntaxElement, SyntaxNode};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::refactoring::function_signature::RsFunctionSignatureConfig;
use crate::utils::search_by_offset::{SearchByOffsetPsiFileExt, find_statements_or_expr_in_range};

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
        OutputVariables::new(None, unit_if_never(expr.type_(db)))
    }

    pub fn named_value(db: &RoverDb, value: &PsiNode<RsPatBinding>) -> OutputVariables {
        OutputVariables::new(
            Some(binding_name(db, value)),
            unit_if_never(value.type_(db)),
        )
    }

    pub fn tuple_named_value(db: &RoverDb, value: &[PsiNode<RsPatBinding>]) -> OutputVariables {
        let names: Vec<String> = value.iter().map(|it| binding_name(db, it)).collect();
        let types: Vec<Ty> = value.iter().map(|it| it.type_(db)).collect();
        OutputVariables::new(
            Some(format!("({})", names.join(", "))),
            Ty::from(TyTuple::new(types)),
        )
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
        let is_mut = value.mutability(db).is_mut();
        let reference = if required_mutable_value {
            required_borrowing
        } else {
            is_mut || required_borrowing
        };
        let mutable = required_mutable_value || is_mut;
        Parameter::new(
            db,
            binding_name(db, value),
            Some(value.type_(db)),
            reference,
            mutable,
            required_mutable_value,
        )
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
        let has_ref_operator = references.iter().any(|it| {
            matches!(
                unary_operator_type(db, it.as_ref()),
                Some(UnaryOperator::Ref | UnaryOperator::RefMut)
            )
        });
        let binding_type = binding.type_(db);
        let required_borrowing = has_ref_operator
            || (is_used_after_end
                && !matches!(binding_type.kind(), TyKind::Reference(_))
                && !impl_lookup.is_copy(&binding_type).is_true());

        let required_mutable_value = binding.mutability(db).is_mut()
            && references.iter().any(|it| {
                if it
                    .element()
                    .ancestor_strict::<PsiNode<RsValueArgumentList>>(db)
                    .is_none()
                {
                    return false;
                }
                matches!(
                    unary_operator_type(db, it.as_ref()),
                    None | Some(UnaryOperator::RefMut)
                )
            });

        Parameter::direct(db, binding, required_borrowing, required_mutable_value)
    }
}

/// Everything needed to extract the selected code into a function.
#[derive(Debug, Clone)]
pub struct RsExtractFunctionConfig {
    pub function: PsiNode<RsFunction>,
    /// The extracted statements, comments and the optional tail expression.
    pub elements: Vec<SyntaxElement>,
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
        elements: Vec<SyntaxElement>,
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
        self.function
            .type_parameters(db)
            .iter()
            .map(|type_parameter| {
                let type_ = type_parameter.declared_type(db);
                let mut bounds = FxHashSet::default();
                for polybound in type_parameter.bounds(db) {
                    let Some(path) = polybound
                        .bound(db)
                        .and_then(|it| it.trait_ref(db))
                        .and_then(|it| it.path(db))
                    else {
                        continue;
                    };
                    for type_argument in path.type_arguments(db) {
                        bounds.extend(type_argument.raw_type(db).types(db));
                    }
                }
                (type_, bounds)
            })
            .collect()
    }

    /// The signature of the function: with the original parameter names when the function is
    /// inserted into the source code (`is_original`), with the renamed ones when it is shown
    /// in the UI.
    fn signature_impl(&self, db: &RoverDb, is_original: bool) -> String {
        let mut signature = String::new();
        if self.visibility_level_public {
            signature.push_str("pub ");
        }
        if self.is_async {
            signature.push_str("async ");
        }
        if self.is_unsafe {
            signature.push_str("unsafe ");
        }
        let parameters = if is_original {
            self.original_parameters_text()
        } else {
            self.parameters_text()
        };
        signature.push_str(&format!(
            "fn {}{}({})",
            self.name,
            self.type_parameters_text(db),
            parameters
        ));
        if let Some(return_type) = self.render_return_type(db) {
            signature.push_str(&format!(" -> {return_type}"));
        }
        signature.push_str(&self.where_clauses_text(db));
        signature
    }

    fn render_return_type(&self, db: &RoverDb) -> Option<String> {
        let output_variables_type = self
            .output_variables
            .type_
            .render_insertion_safe_default(db);
        let control_flow_type = self
            .control_flow
            .as_ref()
            .map(|it| it.type_.render_insertion_safe_default(db))
            .unwrap_or_default();
        match self.return_kind {
            ReturnKind::Value => Some(output_variables_type).filter(|it| it != "()"),
            ReturnKind::Bool => Some("bool".to_owned()),
            ReturnKind::OptionControlFlow => Some(format!("Option<{control_flow_type}>")),
            ReturnKind::OptionValue => Some(format!("Option<{output_variables_type}>")),
            ReturnKind::Result => Some(format!(
                "Result<{output_variables_type}, {control_flow_type}>"
            )),
            ReturnKind::TryOperator => self
                .control_flow
                .as_ref()
                .and_then(|it| it.try_operator_info.as_ref())
                .map(|info| (info.generate_type)(&output_variables_type)),
        }
    }

    pub fn function_text(&self, db: &RoverDb) -> String {
        let mut text = self.signature_impl(db, true);
        let block = match self.elements.as_slice() {
            [SyntaxElement::Node(single)] => RsBlockExpr::cast(single.clone())
                .and_then(|it| PsiNode::<RsBlockExpr>::new(it).block(db)),
            _ => None,
        };
        let body = match block {
            Some(block) => block.text(db),
            None => self.body_text(db),
        };
        text.push_str(&body);
        text
    }

    fn body_text(&self, db: &RoverDb) -> String {
        let mut body_content: Vec<String> = self
            .parameters
            .iter()
            .filter(|it| !it.is_selected)
            .map(|it| {
                let type_text = it
                    .type_
                    .as_ref()
                    .map_or_else(|| "null".to_owned(), |ty| ty_to_string(db, ty));
                format!("let {}: {} ;\n", it.name, type_text)
            })
            .collect();
        body_content.push(self.elements_text());
        if let Some(output_variables_text) = &self.output_variables.expr_text
            && !output_variables_text.is_empty()
        {
            body_content.push(output_variables_text.clone());
        }
        format!("{{\n{}\n}}", body_content.join("\n"))
    }

    /// The text from the first to the last extracted element, including what lies between
    /// them.
    fn elements_text(&self) -> String {
        let (Some(first), Some(last)) = (self.elements.first(), self.elements.last()) else {
            return String::new();
        };
        let mut text = String::new();
        for sibling in first.siblings_with_tokens(Direction::Next) {
            if sibling == *last {
                break;
            }
            text.push_str(&sibling.text());
        }
        text.push_str(&last.text());
        text
    }

    pub fn create(
        db: &RoverDb,
        file: &RsFileBase,
        start: TextSize,
        end: TextSize,
    ) -> Option<RsExtractFunctionConfig> {
        if let Some(config) = RsExtractFunctionConfig::do_create(db, file, start, end) {
            return Some(config);
        }
        let last_element = file
            .as_file()?
            .find_element_at_ignore_whitespace_after(db, end.checked_sub(TextSize::new(1))?)?;
        let kind = last_element.kind();
        if kind == SyntaxKind::COMMA.raw() || kind == SyntaxKind::SEMICOLON.raw() {
            return RsExtractFunctionConfig::do_create(
                db,
                file,
                start,
                last_element.text_range().start(),
            );
        }
        None
    }

    fn do_create(
        db: &RoverDb,
        file: &RsFileBase,
        start: TextSize,
        end: TextSize,
    ) -> Option<RsExtractFunctionConfig> {
        let elements = find_statements_or_expr_in_range(db, file.as_file()?, start, end);
        let (first, last) = (elements.first()?, elements.last()?);

        // The elements must be a part of one function.
        let function = enclosing_function(first)?;
        if enclosing_function(last).as_ref() != Some(&function) {
            return None;
        }
        let element_nodes: Vec<PsiNode<RsNode>> = elements
            .iter()
            .filter_map(|it| it.as_node())
            .map(|it| PsiNode::new(RsNode::from(it.clone())))
            .collect();
        let last = last
            .as_node()
            .map(|it| PsiNode::new(RsNode::from(it.clone())));

        let let_bindings: Vec<PsiNode<RsPatBinding>> = function
            .descendants_of_type::<PsiNode<RsPatBinding>>(db)
            .into_iter()
            .filter(|it| it.text_offset(db) <= end)
            .collect();

        let impl_lookup = ImplLookup::relative_to(db, &function);
        let mut parameters = Vec::new();
        let mut inner_bindings = Vec::new();
        for binding in &let_bindings {
            let offset = binding.text_offset(db);
            let references = local_references(db, binding, &function);
            let is_used_after_end = references
                .iter()
                .any(|it| reference_offset(it.as_ref()) > end);
            if offset >= start && is_used_after_end {
                inner_bindings.push(binding.clone());
            }
            if offset > start {
                continue;
            }
            let targets: Vec<Box<dyn RsReference>> = references
                .into_iter()
                .filter(|it| (start..=end).contains(&reference_offset(it.as_ref())))
                .collect();
            if targets.is_empty() {
                continue;
            }
            parameters.push(Parameter::build(
                db,
                binding,
                &targets,
                is_used_after_end,
                &impl_lookup,
            ));
        }

        let output_variables = match inner_bindings.as_slice() {
            [] => {
                let tail_expr = last.as_ref().and_then(|last| {
                    last.cast::<RsExpr>().or_else(|| {
                        last.cast::<RsExprStmt>()
                            .filter(|it| it.is_tail_stmt(db))
                            .and_then(|it| it.expr(db))
                    })
                });
                match tail_expr {
                    Some(expr) => OutputVariables::direct(db, &expr),
                    None => OutputVariables::new(None, Ty::unit()),
                }
            }
            [binding] => OutputVariables::named_value(db, binding),
            bindings => OutputVariables::tuple_named_value(db, bindings),
        };

        if function.owner(db).is_impl_or_trait()
            && let Some(self_parameter) = function.self_parameter(db)
        {
            let used = local_references(db, &self_parameter, &function)
                .iter()
                .any(|it| (start..=end).contains(&reference_offset(it.as_ref())));
            if used {
                parameters.insert(0, Parameter::self_(self_parameter.text(db)));
            }
        }

        let is_async = function.is_async(db)
            && element_nodes
                .iter()
                .any(|it| contains_await(db, &it.syntax(db)));

        let control_flow = RsExtractFunctionConfig::extract_control_flow(db, &element_nodes);
        let return_kind = RsExtractFunctionConfig::determine_return_kind(
            Some(&output_variables),
            control_flow.as_ref(),
        );
        let is_unsafe = function.is_unsafe(db);
        Some(RsExtractFunctionConfig::new(
            function,
            elements,
            output_variables,
            control_flow,
            return_kind,
            is_async,
            is_unsafe,
            parameters,
        ))
    }

    fn extract_control_flow(
        db: &RoverDb,
        extracted_elements: &[PsiNode<RsNode>],
    ) -> Option<ControlFlow> {
        let ControlFlowElements {
            control_flow_owner,
            control_flow_elements,
        } = find_control_flow_elements(db, extracted_elements)?;
        // Mixing return/break/continue is not supported.
        let kinds: FxHashSet<SyntaxKind> =
            control_flow_elements.iter().map(|it| it.kind()).collect();
        if kinds.len() != 1 {
            return None;
        }
        let element = control_flow_elements.first()?;
        let control_flow_text =
            if let Some(owner) = AnyRsLabelReferenceOwner::from_psi_node(element.clone()) {
                let label = owner
                    .label(db)
                    .map(|it| format!(" {}", it.text(db)))
                    .unwrap_or_default();
                format!("{}{}", owner.operator(db).text(), label)
            } else {
                match element.kind() {
                    SyntaxKind::RET_EXPR => "return".to_owned(),
                    SyntaxKind::TRY_EXPR => "?".to_owned(),
                    kind => {
                        tracing::error!("unexpected control flow element: {kind:?}");
                        return None;
                    }
                }
            };

        let owner = control_flow_owner?;
        let type_ = if let Some(function) = owner.cast::<RsFunction>() {
            function.raw_return_type(db)
        } else if let Some(lambda) = owner.cast::<RsLambdaExpr>() {
            lambda.return_type(db)?
        } else {
            owner.cast::<RsExpr>()?.type_(db)
        };
        let type_ = unit_if_never(type_);

        let try_operator_info = if control_flow_text == "?" {
            Some(RsExtractFunctionConfig::create_try_operator_info(
                db, &owner, &type_,
            )?)
        } else {
            None
        };

        Some(ControlFlow::new(
            control_flow_text,
            type_,
            try_operator_info,
        ))
    }

    fn create_try_operator_info(
        db: &RoverDb,
        context: &PsiNode<RsNode>,
        type_: &Ty,
    ) -> Option<TryOperatorInfo> {
        let known_items = context.known_items(db);
        let TyKind::Adt(adt) = type_.kind() else {
            return None;
        };
        if known_items.option(db).as_ref() == Some(&adt.item) {
            return Some(TryOperatorInfo::new("Some".to_owned(), |it| {
                format!("Option<{it}>")
            }));
        }
        if known_items.result(db).as_ref() == Some(&adt.item) {
            let error_type = adt
                .type_arguments
                .get(1)
                .map_or_else(|| "_".to_owned(), |it| it.render_insertion_safe_default(db));
            return Some(TryOperatorInfo::new("Ok".to_owned(), move |it| {
                format!("Result<{it}, {error_type}>")
            }));
        }
        None
    }

    fn determine_return_kind(
        return_value: Option<&OutputVariables>,
        control_flow: Option<&ControlFlow>,
    ) -> ReturnKind {
        let Some(control_flow) = control_flow else {
            return ReturnKind::Value;
        };
        if control_flow.text == "?" {
            return ReturnKind::TryOperator;
        }
        let has_return_value = return_value.is_some_and(|it| !it.type_.is_unit());
        let has_control_flow_value = !control_flow.type_.is_unit();
        match (has_return_value, has_control_flow_value) {
            (false, false) => ReturnKind::Bool,
            (false, true) => ReturnKind::OptionControlFlow,
            (true, false) => ReturnKind::OptionValue,
            (true, true) => ReturnKind::Result,
        }
    }
}

impl RsFunctionSignatureConfig for RsExtractFunctionConfig {
    fn function(&self) -> &PsiNode<RsFunction> {
        &self.function
    }

    fn type_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeParameter>> {
        let bounds = self.type_parameter_bounds(db);
        let mut param_and_return_types = FxHashSet::default();
        for ty in self.parameters_and_return_types() {
            param_and_return_types.extend(ty.types(db));
            param_and_return_types.extend(ty.depend_types(&bounds));
        }
        self.function
            .type_parameters(db)
            .into_iter()
            .filter(|it| param_and_return_types.contains(&it.declared_type(db)))
            .collect()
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
        fn collect(db: &RoverDb, ty: &Ty, types: &mut FxHashSet<Ty>) {
            types.insert(ty.clone());
            for it in ty.type_parameter_values(db).types() {
                collect(db, it, types);
            }
        }

        let mut types = FxHashSet::default();
        collect(db, self, &mut types);
        types
    }

    fn depend_types(&self, bound_map: &FxHashMap<Ty, FxHashSet<Ty>>) -> FxHashSet<Ty> {
        fn collect(ty: &Ty, bound_map: &FxHashMap<Ty, FxHashSet<Ty>>, types: &mut FxHashSet<Ty>) {
            let Some(bounds) = bound_map.get(ty) else {
                return;
            };
            let bounds: Vec<Ty> = bounds
                .iter()
                .filter(|it| !types.contains(*it))
                .cloned()
                .collect();
            types.extend(bounds.iter().cloned());
            for bound in &bounds {
                collect(bound, bound_map, types);
            }
        }

        let mut types = FxHashSet::default();
        collect(self, bound_map, &mut types);
        types
    }
}

fn binding_name(db: &RoverDb, binding: &PsiNode<RsPatBinding>) -> String {
    binding
        .reference_name(db)
        .map(String::from)
        .unwrap_or_default()
}

/// `Ty.toString()` of IntelliJ-Rust.
fn ty_to_string(db: &RoverDb, ty: &Ty) -> String {
    ty.render(
        db,
        None,
        usize::MAX,
        "<unknown>",
        "<anonymous>",
        "'<unknown>",
        "<unknown>",
        "{integer}",
        "{float}",
        &FxHashSet::default(),
        true,
        false,
        false,
        false,
    )
}

/// The operator of the unary expression the element of `reference` is nested in.
fn unary_operator_type(db: &RoverDb, reference: &dyn RsReference) -> Option<UnaryOperator> {
    reference
        .element()
        .ancestor_strict::<PsiNode<RsUnaryExpr>>(db)
        .map(|it| it.operator_type(db))
}

fn reference_offset(reference: &dyn RsReference) -> TextSize {
    reference.element().text_range().start()
}

/// The references to `target` within `function`.
fn local_references(
    db: &RoverDb,
    target: &impl RsElement,
    function: &PsiNode<RsFunction>,
) -> Vec<Box<dyn RsReference>> {
    let scope = function.file_id().map(|it| GlobalSearchScope::files([it]));
    let tree_id = function.tree_id();
    let range = function.text_range();
    target
        .search_references(db, scope)
        .into_iter()
        .filter(|it| {
            let element = it.element();
            element.tree_id() == tree_id && range.contains_range(element.text_range())
        })
        .collect()
}

fn enclosing_function(element: &SyntaxElement) -> Option<PsiNode<RsFunction>> {
    element
        .parent()?
        .ancestors()
        .find_map(RsFunction::cast)
        .map(PsiNode::new)
}

/// Whether `node` contains an `.await` outside of async blocks and async closures.
fn contains_await(db: &RoverDb, node: &SyntaxNode) -> bool {
    let psi = PsiNode::new(RsNode::from(node.clone()));
    if let Some(field_lookup) = psi.cast::<RsFieldLookup>() {
        return field_lookup.is_async(db);
    }
    if psi.cast::<RsBlockExpr>().is_some_and(|it| it.is_async(db))
        || psi.cast::<RsLambdaExpr>().is_some_and(|it| it.is_async(db))
    {
        return false;
    }
    node.children().any(|child| contains_await(db, &child))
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
    let mut control_flow_owners = FxHashSet::default();
    let mut control_flow_elements_list = Vec::new();
    for extracted_element in extracted_elements {
        for element in control_flow_elements(db, extracted_element) {
            let owner = find_control_flow_owner(db, &element);
            if owner
                .as_ref()
                .is_some_and(|owner| extracted_element.is_ancestor_of(db, owner))
            {
                continue;
            }
            control_flow_owners.insert(owner);
            control_flow_elements_list.push(element);
        }
    }

    if control_flow_owners.len() != 1 {
        return None;
    }
    let control_flow_owner = control_flow_owners.into_iter().next()?;
    Some(ControlFlowElements {
        control_flow_owner,
        control_flow_elements: control_flow_elements_list,
    })
}

fn control_flow_elements(db: &RoverDb, element: &PsiNode<RsNode>) -> Vec<PsiNode<RsNode>> {
    fn collect(node: &SyntaxNode, elements: &mut Vec<PsiNode<RsNode>>) {
        let kind = SyntaxKind::from_raw(node.kind());
        if matches!(
            kind,
            Some(
                SyntaxKind::RET_EXPR
                    | SyntaxKind::BREAK_EXPR
                    | SyntaxKind::CONT_EXPR
                    | SyntaxKind::TRY_EXPR
            )
        ) {
            elements.push(PsiNode::new(RsNode::from(node.clone())));
        }
        if matches!(kind, Some(SyntaxKind::FUNCTION | SyntaxKind::LAMBDA_EXPR)) {
            return;
        }
        for child in node.children() {
            collect(&child, elements);
        }
    }

    let mut elements = Vec::new();
    collect(&element.syntax(db), &mut elements);
    elements
}

/// The element a control flow expression transfers control out of:
///
/// - `fn func() { return; }`: the `RsFunction`
/// - `|| { return; }`: the `RsLambdaExpr`
/// - `loop { break; }`: the loop
/// - `'label: { break 'label; }`: the `RsBlockExpr`
fn find_control_flow_owner(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<PsiNode<RsNode>> {
    match element.kind() {
        SyntaxKind::RET_EXPR | SyntaxKind::TRY_EXPR => element
            .ancestor_strict::<AnyRsFunctionOrLambda>(db)
            .map(|it| it.psi()),
        _ => {
            let owner = AnyRsLabelReferenceOwner::from_psi_node(element.clone())?;
            match owner.label(db) {
                None => element
                    .ancestor_strict::<AnyRsLooplikeExpr>(db)
                    .map(|it| it.psi()),
                Some(label) => label.reference(db)?.resolve(db)?.parent(db),
            }
        }
    }
}
