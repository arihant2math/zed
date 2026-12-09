//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ChangeFunctionSignatureFix.kt

use rover_base::bundle::RsBundle;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::PsiNode;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsFunction, RsPat, RsValueArgumentList};
use rustc_hash::FxHashSet;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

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
        let fix_text = ChangeFunctionSignatureFix::fix_text(db, &argument_list, function, &signature);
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
        todo!()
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
        todo!()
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
        todo!()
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
    todo!()
}

/// The name of the binding a path expression refers to, or a name suggested by the expression.
fn suggest_name(db: &RoverDb, expr: &PsiNode<RsExpr>) -> String {
    todo!()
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
    todo!()
}

/// A signature matching parameters and arguments pairwise: the types of `error_arguments` are
/// changed, missing parameters are added and extra parameters are removed at the end.
fn calculate_signature_without_insertion(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
    args: &PsiNode<RsValueArgumentList>,
    error_arguments: &FxHashSet<PsiNode<RsExpr>>,
) -> Signature {
    todo!()
}

/// The arguments of a call, without the `self` argument of a UFCS method call.
fn get_effective_arguments(
    db: &RoverDb,
    args: &PsiNode<RsValueArgumentList>,
    function: &PsiNode<RsFunction>,
) -> Vec<PsiNode<RsExpr>> {
    todo!()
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
    KeepParameter { parameter_index: usize },
    InsertArgument { argument_index: usize },
    /// Parameters are only removed at the end.
    RemoveParameter,
    ChangeParameterType { argument_index: usize },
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
    todo!()
}
