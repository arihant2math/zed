//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ChangeFunctionSignatureFix.kt

use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_base::stdext::number_suffix;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{RsFunctionExt, RsNamedElement, RsReferenceElement};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::rs_reference::RsReference;
use rover_core::types::extensions::{
    ExtensionsPsiElementExt, ExtensionsRsElementExt, ExtensionsRsExprExt,
    ExtensionsRsTypeReferenceExt,
};
use rover_core::types::ty::Ty;
use rover_core::utils::rs_diagnostic::RsDiagnosticKind;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsExpr, RsFunction, RsPat, RsPatBinding, RsPatIdent, RsPathExpr, RsValueArgumentList,
};
use rustc_hash::FxHashSet;

use crate::annotator::rs_error_annotator::RsErrorAnnotatorRsValueArgumentListExt;
use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::framework::refactoring::RefactoringUi;
use crate::refactoring::change_signature::{
    Parameter, ParameterProperty, RsChangeFunctionSignatureConfig, RsChangeSignatureHandler,
    run_change_signature_refactoring,
};
use crate::refactoring::rs_name_suggestions::RsNameSuggestionsRsExprExt;

/// The priority of an action among the actions available at a place, IntelliJ's
/// `PriorityAction.Priority`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Priority {
    Top,
    High,
    Normal,
    Low,
    Bottom,
}

/// Adds, removes or changes the types of the parameters of a function to match the arguments
/// of a call.
#[derive(Debug, Clone)]
pub struct ChangeFunctionSignatureFix {
    argument_list: PsiNode<RsValueArgumentList>,
    signature: Signature,
    priority: Option<Priority>,
    fix_text: String,
}

impl ChangeFunctionSignatureFix {
    fn new(
        db: &RoverDb,
        argument_list: PsiNode<RsValueArgumentList>,
        function: &PsiNode<RsFunction>,
        signature: Signature,
        priority: Option<Priority>,
    ) -> ChangeFunctionSignatureFix {
        let fix_text =
            ChangeFunctionSignatureFix::fix_text(db, &argument_list, function, &signature);
        ChangeFunctionSignatureFix {
            argument_list,
            signature,
            priority,
            fix_text,
        }
    }

    /// Describes a single change of a parameter, or the whole new signature if several
    /// parameters change.
    fn fix_text(
        db: &RoverDb,
        argument_list: &PsiNode<RsValueArgumentList>,
        function: &PsiNode<RsFunction>,
        signature: &Signature,
    ) -> String {
        let callable_type = if function.is_method(db) {
            RsBundle::message("intention.name.method", &[])
        } else {
            RsBundle::message("intention.name.function", &[])
        };
        let name = function.name(db).unwrap_or_default();
        let changes: Vec<_> = signature
            .actions
            .iter()
            .enumerate()
            .filter(|(_, action)| !matches!(action, SignatureAction::KeepParameter { .. }))
            .collect();
        let arguments = get_effective_arguments(db, argument_list, function);
        let parameters = function.value_parameters(db);

        if let [(index, action)] = changes[..] {
            let index_offset = index + 1;
            let ordinal = RsBundle::message(
                "intention.name.",
                &[&index_offset, &number_suffix(index_offset as i32)],
            );
            let parameter_format = parameters
                .get(index)
                .and_then(|parameter| parameter.syntax_node(db).pat())
                .map(|pat| format_parameter(db, &PsiNode::new(pat), index))
                .unwrap_or_default();

            match action {
                SignatureAction::ChangeParameterType { argument_index } => {
                    let argument_type = arguments[*argument_index].type_(db);
                    RsBundle::message(
                        "intention.name.change.type.to",
                        &[
                            &parameter_format,
                            &callable_type,
                            &name,
                            &render_type(db, &argument_type),
                        ],
                    )
                }
                SignatureAction::InsertArgument { argument_index } => {
                    let argument_type = arguments[*argument_index].type_(db);
                    RsBundle::message(
                        "intention.name.add.as.parameter.to",
                        &[
                            &render_type(db, &argument_type),
                            &ordinal,
                            &callable_type,
                            &name,
                        ],
                    )
                }
                SignatureAction::RemoveParameter => RsBundle::message(
                    "intention.name.remove.from",
                    &[&parameter_format, &callable_type, &name],
                ),
                SignatureAction::KeepParameter { .. } => {
                    unreachable!("kept parameters are filtered out")
                }
            }
        } else {
            let signature_text = signature
                .actions
                .iter()
                .filter_map(|action| match action {
                    SignatureAction::InsertArgument { argument_index } => {
                        let argument_type = arguments[*argument_index].type_(db);
                        Some(RsBundle::message(
                            "intention.name.b.b2",
                            &[&render_type(db, &argument_type)],
                        ))
                    }
                    SignatureAction::KeepParameter { parameter_index } => {
                        let parameter_type = parameters[*parameter_index]
                            .type_reference(db)
                            .map_or_else(Ty::unknown, |it| it.norm_type(db));
                        Some(render_type(db, &parameter_type))
                    }
                    SignatureAction::ChangeParameterType { argument_index } => {
                        let argument_type = arguments[*argument_index].type_(db);
                        Some(RsBundle::message(
                            "intention.name.b.b",
                            &[&render_type(db, &argument_type)],
                        ))
                    }
                    SignatureAction::RemoveParameter => None,
                })
                .collect::<Vec<_>>()
                .join(", ");

            RsBundle::message(
                "intention.name.html.change.signature.to.html",
                &[&name, &signature_text],
            )
        }
    }

    pub fn priority(&self) -> Priority {
        self.priority.unwrap_or(Priority::Normal)
    }

    /// The fixes making the signature of `function` match `arguments`, one per distinct
    /// signature: if there are more arguments than parameters, the signatures inserting the
    /// extra arguments scanning forward and backward, otherwise the signature changing the
    /// types of mismatched arguments and adding or removing parameters at the end.
    pub fn create_if_compatible(
        db: &RoverDb,
        arguments: &PsiNode<RsValueArgumentList>,
        function: &PsiNode<RsFunction>,
    ) -> Vec<ChangeFunctionSignatureFix> {
        if !RsChangeSignatureHandler::is_change_signature_available(db, function) {
            return Vec::new();
        }
        let Some(context) = arguments.get_function_call_context(db) else {
            return Vec::new();
        };

        let argument_exprs = argument_exprs(db, arguments);
        let error_keys: FxHashSet<_> = arguments
            .inference(db)
            .map(|inference| {
                inference
                    .diagnostics
                    .iter()
                    .filter(|diagnostic| matches!(diagnostic.kind, RsDiagnosticKind::TypeError(_)))
                    .map(|diagnostic| diagnostic.element)
                    .collect()
            })
            .unwrap_or_default();
        let error_arguments: FxHashSet<PsiNode<RsExpr>> = argument_exprs
            .iter()
            .filter(|expr| error_keys.contains(&expr.node_key()))
            .cloned()
            .collect();

        // Makes sure that there is only a single fix for a given signature
        let mut signature_to_fix: IndexMap<Signature, ChangeFunctionSignatureFix> = IndexMap::new();

        if context.expected_parameter_count < argument_exprs.len() {
            let effective_argument_count = get_effective_arguments(db, arguments, function).len();

            for (direction, priority) in [
                (ArgumentScanDirection::Forward, Priority::High),
                (ArgumentScanDirection::Backward, Priority::Normal),
            ] {
                let signature =
                    calculate_signature_with_insertion(db, function, arguments, direction);

                // Check if parameter count would match the current argument count
                if signature.get_actual_parameter_count() != effective_argument_count as isize {
                    continue;
                }

                let fix = ChangeFunctionSignatureFix::new(
                    db,
                    arguments.clone(),
                    function,
                    signature.clone(),
                    Some(priority),
                );
                signature_to_fix.insert(signature, fix);
            }
        }

        if signature_to_fix.is_empty() {
            let simple_signature =
                calculate_signature_without_insertion(db, function, arguments, &error_arguments);
            if !simple_signature
                .actions
                .iter()
                .all(|action| matches!(action, SignatureAction::KeepParameter { .. }))
            {
                let fix = ChangeFunctionSignatureFix::new(
                    db,
                    arguments.clone(),
                    function,
                    simple_signature.clone(),
                    None,
                );
                signature_to_fix.insert(simple_signature, fix);
            }
        }

        signature_to_fix.into_values().collect()
    }
}

impl RsQuickFixBase for ChangeFunctionSignatureFix {
    type Element = PsiNode<RsValueArgumentList>;

    fn element(&self) -> &PsiNode<RsValueArgumentList> {
        &self.argument_list
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.change.function.signature", &[])
    }

    fn text(&self) -> String {
        self.fix_text.clone()
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsValueArgumentList>) {
        let db = ctx.db;
        let Some(context) = element.get_function_call_context(db) else {
            return;
        };
        let Some(function) = context.function else {
            return;
        };

        let mut used_names = FxHashSet::default();
        get_existing_parameter_names(db, &mut used_names, &function);

        let mut config = RsChangeFunctionSignatureConfig::create(db, &function);
        let factory = RsPsiFactory::new();

        let arguments = get_effective_arguments(db, element, &function);
        let new_type_property = |ty: &Ty| {
            let type_text = render_type(db, ty);
            let type_reference = factory
                .try_create_type(&type_text)
                .unwrap_or_else(|| factory.create_type("()"));
            ParameterProperty::from_item(Some(PsiNode::new(type_reference)))
        };

        let mut parameter_index = 0;
        for (index, item) in self.signature.actions.iter().enumerate() {
            match item {
                SignatureAction::InsertArgument { argument_index } => {
                    let Some(expr) = arguments.get(*argument_index) else {
                        continue;
                    };
                    let ty = expr.type_(db);
                    let name = generate_name(&suggest_name(db, expr), &mut used_names);

                    let parameter = Parameter::new(
                        factory,
                        name,
                        new_type_property(&ty),
                        None,
                        ParameterProperty::Empty,
                    );
                    let index = index.min(config.parameters.len());
                    config.parameters.insert(index, parameter);
                    config.additional_types_to_import.push(ty);
                    parameter_index += 1;
                }
                SignatureAction::RemoveParameter => {
                    if parameter_index < config.parameters.len() {
                        config.parameters.remove(parameter_index);
                    }
                }
                SignatureAction::ChangeParameterType { argument_index } => {
                    let Some(original) = config.parameters.get(parameter_index) else {
                        continue;
                    };
                    let Some(expr) = arguments.get(*argument_index) else {
                        continue;
                    };
                    let ty = expr.type_(db);
                    let parameter = Parameter::new(
                        factory,
                        original.pat_text.clone(),
                        new_type_property(&ty),
                        original.index,
                        ParameterProperty::Empty,
                    );
                    config.parameters[parameter_index] = parameter;
                    config.additional_types_to_import.push(ty);
                    parameter_index += 1;
                }
                SignatureAction::KeepParameter { .. } => parameter_index += 1,
            }
        }

        let ui = match ctx.ui.as_mut() {
            Some(ui) => Some(&mut **ui as &mut dyn RefactoringUi),
            None => None,
        };
        if let Err(error) = run_change_signature_refactoring(db, &mut ctx.transaction, ui, config) {
            tracing::warn!("failed to change the signature of a function: {error:?}");
        }
    }
}

/// The order in which parameters and arguments are matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArgumentScanDirection {
    Forward,
    Backward,
}

impl ArgumentScanDirection {
    /// `items` in the scan order.
    pub fn map<T>(self, mut items: Vec<T>) -> Vec<T> {
        if self == ArgumentScanDirection::Backward {
            items.reverse();
        }
        items
    }
}

/// "parameter `name`" for a binding pattern, "`2nd` parameter" otherwise.
fn format_parameter(db: &RoverDb, pat: &PsiNode<RsPat>, index: usize) -> String {
    if let Some(pat_ident) = pat.cast::<RsPatIdent>() {
        let name = pat_ident
            .try_syntax_node(db)
            .and_then(|it| it.pat_binding())
            .and_then(|binding| PsiNode::new(binding).name(db))
            .unwrap_or_default();
        format!("parameter `{name}`")
    } else {
        let num = index + 1;
        format!("`{num}{}` parameter", number_suffix(num as i32))
    }
}

/// The name of the binding a path expression refers to, or a name suggested by the expression.
fn suggest_name(db: &RoverDb, expr: &PsiNode<RsExpr>) -> String {
    if let Some(path_expr) = expr.cast::<RsPathExpr>() {
        let binding_name = path_expr
            .path(db)
            .and_then(|path| path.reference(db))
            .and_then(|reference| reference.resolve(db))
            .and_then(|resolved| resolved.cast::<PsiNode<RsPatBinding>>())
            .and_then(|binding| binding.name(db));

        if let Some(name) = binding_name {
            return name.to_string();
        }
    }

    expr.suggested_names(db).default
}

/// `default_name`, suffixed with the first number that makes it unused.
fn generate_name(default_name: &str, used_names: &mut FxHashSet<String>) -> String {
    let mut name = default_name.to_owned();
    let mut index = 0;
    while used_names.contains(&name) {
        name = format!("{default_name}{index}");
        index += 1;
    }
    used_names.insert(name.clone());
    name
}

/// A signature in `direction` inserting the arguments that do not match the parameters, possibly
/// in the middle. There must be more arguments than parameters.
fn calculate_signature_with_insertion(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
    argument_list: &PsiNode<RsValueArgumentList>,
    direction: ArgumentScanDirection,
) -> Signature {
    let parameters = function.value_parameters(db);
    let arguments = get_effective_arguments(db, argument_list, function);

    if parameters.is_empty() {
        return Signature {
            actions: (0..arguments.len())
                .map(|argument_index| SignatureAction::InsertArgument { argument_index })
                .collect(),
        };
    }

    let lookup = function.impl_lookup(db);
    let ctx = lookup.ctx();

    let parameter_order = direction.map((0..parameters.len()).collect());
    let argument_order = direction.map((0..arguments.len()).collect());

    let mut insertions = Vec::new();
    let mut next_parameter = 0;
    for &argument_index in &argument_order {
        let argument_type = arguments[argument_index].type_(db);
        let matches_parameter = parameter_order.get(next_parameter).is_some_and(|&index| {
            let parameter_type = parameters[index]
                .type_reference(db)
                .map_or_else(Ty::unknown, |it| it.norm_type_impl_lookup(db, &lookup));
            ctx.combine_types(&parameter_type, &argument_type).is_ok()
        });
        if matches_parameter {
            insertions.push(SignatureAction::KeepParameter {
                parameter_index: parameter_order[next_parameter],
            });
            next_parameter += 1;
        } else {
            insertions.push(SignatureAction::InsertArgument { argument_index });
        }
    }

    insertions.extend(
        parameter_order[next_parameter..]
            .iter()
            .map(|&parameter_index| SignatureAction::KeepParameter { parameter_index }),
    );

    Signature {
        actions: direction.map(insertions),
    }
}

/// A signature matching parameters and arguments pairwise: the types of `error_arguments` are
/// changed, missing parameters are added and extra parameters are removed at the end.
fn calculate_signature_without_insertion(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
    args: &PsiNode<RsValueArgumentList>,
    error_arguments: &FxHashSet<PsiNode<RsExpr>>,
) -> Signature {
    let parameters = function.value_parameters(db);
    let arguments = get_effective_arguments(db, args, function);

    let length = arguments.len().max(parameters.len());
    let actions = (0..length)
        .map(|index| {
            if index >= arguments.len() {
                SignatureAction::RemoveParameter
            } else if index >= parameters.len() {
                SignatureAction::InsertArgument {
                    argument_index: index,
                }
            } else if error_arguments.contains(&arguments[index]) {
                SignatureAction::ChangeParameterType {
                    argument_index: index,
                }
            } else {
                SignatureAction::KeepParameter {
                    parameter_index: index,
                }
            }
        })
        .collect();

    Signature { actions }
}

/// The arguments of a call, without the `self` argument of a UFCS method call.
fn get_effective_arguments(
    db: &RoverDb,
    args: &PsiNode<RsValueArgumentList>,
    function: &PsiNode<RsFunction>,
) -> Vec<PsiNode<RsExpr>> {
    let mut arguments = argument_exprs(db, args);

    let is_ufcs = function.is_method(db)
        && args
            .parent(db)
            .is_some_and(|parent| parent.kind() == SyntaxKind::CALL_EXPR);
    if is_ufcs && !arguments.is_empty() {
        arguments.remove(0);
    }
    arguments
}

fn argument_exprs(db: &RoverDb, args: &PsiNode<RsValueArgumentList>) -> Vec<PsiNode<RsExpr>> {
    args.try_syntax_node(db)
        .map(|list| list.expr_list().map(PsiNode::new).collect())
        .unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Signature {
    actions: Vec<SignatureAction>,
}

impl Signature {
    /// The number of parameters of the function after applying the actions.
    fn get_actual_parameter_count(&self) -> isize {
        self.actions
            .iter()
            .map(|action| match action {
                SignatureAction::RemoveParameter => -1,
                _ => 1,
            })
            .sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum SignatureAction {
    KeepParameter {
        parameter_index: usize,
    },
    InsertArgument {
        argument_index: usize,
    },
    /// Parameters are only removed at the end.
    RemoveParameter,
    ChangeParameterType {
        argument_index: usize,
    },
}

fn render_type(db: &RoverDb, ty: &Ty) -> String {
    ty.render_insertion_safe_default(db)
}

/// Adds the names of the bindings in the parameters of `function` to `used_names`.
fn get_existing_parameter_names(
    db: &RoverDb,
    used_names: &mut FxHashSet<String>,
    function: &PsiNode<RsFunction>,
) {
    let Some(parameter_list) = function.value_parameter_list(db) else {
        return;
    };
    for binding in parameter_list.descendants_of_type::<PsiNode<RsPatBinding>>(db) {
        if let Some(identifier) = binding.try_syntax_node(db).and_then(|it| it.identifier()) {
            used_names.insert(identifier.text().to_owned());
        }
    }
}
