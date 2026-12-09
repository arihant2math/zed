//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineFunction/RsInlineFunctionProcessor.kt

use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::ext::RsNamedElement;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_core::types::Substitution;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::generated::nodes::{
    RsBlock, RsCallExpr, RsExpr, RsFunction, RsLetDecl, RsMethodCall, RsPat, RsPatBinding, RsPath,
    RsStmt, RsUseSpeck,
};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::FxHashSet;

use crate::framework::refactoring::{RefactoringConflict, RefactoringContext};
use crate::refactoring::RsInlineUsageViewDescriptor;

/// A reference to the inlined function found by [`RsInlineFunctionProcessor::find_usages`].
pub struct InlineFunctionUsage {
    pub reference: Box<dyn RsReference>,
    pub kind: InlineFunctionUsageKind,
}

pub enum InlineFunctionUsageKind {
    Call(CallUsage),
    /// `use inner::foo;`
    UseSpeck {
        use_speck: PsiNode<RsUseSpeck>,
    },
    /// `bar(foo);`
    Reference,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CallUsage {
    /// `foo()`
    FunctionCall { function_call: PsiNode<RsCallExpr> },
    /// `foo.func()`
    MethodCall { method_call: PsiNode<RsMethodCall> },
}

impl CallUsage {
    fn get_substitution(&self, db: &RoverDb) -> Option<Substitution> {
        todo!()
    }
}

/// Inlines the calls of a function.
///
/// Algorithm overview:
/// - Copy function for each invocation
/// - If it is method, we rewrite the call in UFCS, and transform `self` parameter to usual
///   parameter
/// - Match arguments and parameters
///   - We need to replace usages of each parameter in function body with something
///   - If argument is simple expression or variable, substitute it directly
///   - Otherwise add new let-declaration to function call context, and replace with this new
///     variable
///   - Note about ref: in case `foo(&a);` we may substitute either `&a` or `a` depending on
///     usage, e.g. `bar(p)` -> `bar(&a)` and `p.bar()` -> `a.bar()`
/// - Substitute function call with function body
///   - Function call is statement -> replace it with body directly
///   - Function body is single expression -> replace function call in any context
///   - Function call is used as variable initialization - replace let declaration if possible
///   - Common case: replace function call with return value, remaining function body insert to
///     enclosing block
pub struct RsInlineFunctionProcessor {
    original_function: PsiNode<RsFunction>,
    reference: Option<Box<dyn RsReference>>,
    inline_this_only: bool,
    remove_definition: bool,
    factory: RsPsiFactory,
}

impl RsInlineFunctionProcessor {
    pub fn new(
        original_function: PsiNode<RsFunction>,
        reference: Option<Box<dyn RsReference>>,
        inline_this_only: bool,
        remove_definition: bool,
    ) -> RsInlineFunctionProcessor {
        RsInlineFunctionProcessor {
            original_function,
            reference,
            inline_this_only,
            remove_definition,
            factory: RsPsiFactory::new(),
        }
    }

    /// Finds the usages, sorted by descending start offset so that nested calls are handled
    /// first: `foo(foo())`.
    pub fn find_usages(&self, db: &RoverDb) -> Vec<InlineFunctionUsage> {
        todo!()
    }

    fn create_usage_info(
        &self,
        db: &RoverDb,
        reference: Box<dyn RsReference>,
    ) -> InlineFunctionUsage {
        todo!()
    }

    pub fn preprocess_usages(
        &self,
        db: &RoverDb,
        usages: &[InlineFunctionUsage],
    ) -> Vec<RefactoringConflict> {
        todo!()
    }

    pub fn perform_refactoring(
        &self,
        db: &RoverDb,
        usages: &[InlineFunctionUsage],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }

    /// Finds the usages, asks the user to confirm the conflicts and performs the refactoring.
    pub fn run(&self, ctx: &mut RefactoringContext<'_>) -> Result<(), PsiTransactionError> {
        let usages = self.find_usages(ctx.db);
        let conflicts = self.preprocess_usages(ctx.db, &usages);
        if !ctx.check_conflicts(conflicts) {
            return Ok(());
        }
        self.perform_refactoring(ctx.db, &usages, &mut ctx.transaction)
    }

    fn handle_usage(
        &self,
        db: &RoverDb,
        usage: &InlineFunctionUsage,
        function: &PsiNode<RsFunction>,
        transaction: &mut PsiTransaction,
    ) -> Result<bool, PsiTransactionError> {
        todo!()
    }

    fn inline_call_usage(
        &self,
        db: &RoverDb,
        usage: &CallUsage,
        function: &PsiNode<RsFunction>,
        transaction: &mut PsiTransaction,
    ) -> Result<bool, PsiTransactionError> {
        todo!()
    }

    /// `self.foo(arg1, arg2)` -> [`&self`, `arg1`, `arg2`]
    fn get_arguments_of_method_call(
        &self,
        db: &RoverDb,
        method_call: &PsiNode<RsMethodCall>,
        function: &PsiNode<RsFunction>,
    ) -> Option<Vec<PsiNode<RsExpr>>> {
        todo!()
    }

    fn preprocess_function(
        &self,
        db: &RoverDb,
        original_function: &PsiNode<RsFunction>,
    ) -> PsiNode<RsFunction> {
        todo!()
    }

    /// `fn foo(&self, a: i32)` to `fn foo(self1: &Self, a: i32)`
    fn replace_self_parameter(
        &self,
        db: &RoverDb,
        method: &PsiNode<RsFunction>,
        editor: &mut SyntaxEditor,
    ) {
        todo!()
    }

    fn replace_return_with_tail_expr(
        &self,
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
        editor: &mut SyntaxEditor,
    ) {
        todo!()
    }

    pub fn get_command_name(&self, db: &RoverDb) -> String {
        RsBundle::message(
            "command.name.inline.function",
            &[&self.original_function.name(db).unwrap_or_default().as_str()],
        )
    }

    pub fn create_usage_view_descriptor(
        &self,
        _usages: &[InlineFunctionUsage],
    ) -> RsInlineUsageViewDescriptor {
        RsInlineUsageViewDescriptor {
            element: self.original_function.clone().into(),
            header: RsBundle::message("list.item.function.to.inline", &[]),
        }
    }

    pub fn get_elements_to_write(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        todo!()
    }

    pub fn does_function_have_multiple_returns(db: &RoverDb, fn_: &PsiNode<RsFunction>) -> bool {
        todo!()
    }

    pub fn is_function_recursive(db: &RoverDb, fn_: &PsiNode<RsFunction>) -> bool {
        todo!()
    }

    /// Whether inlining `fn_` at `element` would put statements into a `while` loop condition.
    pub fn check_if_loop_condition(
        db: &RoverDb,
        fn_: &PsiNode<RsFunction>,
        element: &AnyRsElement,
    ) -> bool {
        todo!()
    }
}

fn is_first_parameter_reference(db: &RoverDb, function: &PsiNode<RsFunction>) -> bool {
    todo!()
}

struct InlineSingleUsage {
    arguments: Vec<PsiNode<RsExpr>>,
    usage: CallUsage,
    original_function: PsiNode<RsFunction>,
    /// The expression which should be replaced by function body.
    function_call: PsiNode<RsExpr>,
    factory: RsPsiFactory,
    function: PsiNode<RsFunction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum VariableArgumentType {
    Plain,
    Ref,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct VariableArgumentInfo {
    path: PsiNode<RsPath>,
    name: String,
    type_: VariableArgumentType,
}

impl InlineSingleUsage {
    fn new(
        db: &RoverDb,
        arguments: Vec<PsiNode<RsExpr>>,
        usage: CallUsage,
        original_function: PsiNode<RsFunction>,
        function: PsiNode<RsFunction>,
        file_editor: &mut SyntaxEditor,
    ) -> InlineSingleUsage {
        todo!()
    }

    fn invoke(self, db: &RoverDb, file_editor: &mut SyntaxEditor) -> bool {
        todo!()
    }

    fn match_parameters_and_arguments(
        &self,
        db: &RoverDb,
    ) -> Option<Vec<(PsiNode<RsPat>, PsiNode<RsExpr>)>> {
        todo!()
    }

    fn substitute_parameters_in_function_body(
        &self,
        db: &RoverDb,
        parameters_and_arguments: &[(PsiNode<RsPat>, PsiNode<RsExpr>)],
        editor: &mut SyntaxEditor,
        file_editor: &mut SyntaxEditor,
    ) -> Vec<RsLetDecl> {
        todo!()
    }

    fn try_substitute_parameter_directly(
        &self,
        db: &RoverDb,
        parameter: &PsiNode<RsPat>,
        argument: &PsiNode<RsExpr>,
        editor: &mut SyntaxEditor,
        file_editor: &mut SyntaxEditor,
    ) -> bool {
        todo!()
    }

    fn try_substitute_simple_literal(
        &self,
        db: &RoverDb,
        argument: &PsiNode<RsExpr>,
        usages: &[AnyRsElement],
        editor: &mut SyntaxEditor,
    ) -> bool {
        todo!()
    }

    /// `foo(a)` or `foo(&a)` or `foo(&mut a)`
    /// `fn foo(p: i32)` or `fn foo(mut p: i32)`
    fn try_substitute_variable(
        &self,
        db: &RoverDb,
        parameter_usages: &[AnyRsElement],
        parameter_is_mut: bool,
        argument_expr: &PsiNode<RsExpr>,
        editor: &mut SyntaxEditor,
        file_editor: &mut SyntaxEditor,
    ) -> bool {
        todo!()
    }

    fn substitute_variable_passed_by_value(
        &self,
        db: &RoverDb,
        argument: &VariableArgumentInfo,
        parameter_usages: &[AnyRsElement],
        parameter_is_mut: bool,
        editor: &mut SyntaxEditor,
        file_editor: &mut SyntaxEditor,
    ) -> bool {
        todo!()
    }

    fn substitute_variable_passed_by_reference(
        &self,
        db: &RoverDb,
        argument: &VariableArgumentInfo,
        argument_expr: &PsiNode<RsExpr>,
        parameter_usages: &[AnyRsElement],
        editor: &mut SyntaxEditor,
    ) -> bool {
        todo!()
    }

    /// `func(a);`         RsPathExpr
    /// `func(&a);`        RsUnaryExpr -> RsPathExpr
    /// `func(&mut a);`    RsUnaryExpr -> RsPathExpr
    fn parse_expr_as_variable_argument(
        &self,
        db: &RoverDb,
        argument: &PsiNode<RsExpr>,
    ) -> Option<VariableArgumentInfo> {
        todo!()
    }

    /// See `test substitute plain variable argument to mut parameter`.
    fn try_make_declaration_mutable(
        &self,
        db: &RoverDb,
        argument: &PsiNode<RsPath>,
        file_editor: &mut SyntaxEditor,
    ) -> bool {
        todo!()
    }

    fn is_last_usage_of_declaration(
        &self,
        db: &RoverDb,
        declaration: &PsiNode<RsPatBinding>,
        usage: &PsiNode<RsPath>,
    ) -> bool {
        todo!()
    }

    fn prepare_function_call(
        db: &RoverDb,
        usage: &CallUsage,
        original_function: &PsiNode<RsFunction>,
        file_editor: &mut SyntaxEditor,
    ) -> PsiNode<RsExpr> {
        todo!()
    }

    /// `foo().await` -> `foo()`, where `expr` is `foo()`.
    fn unwrap_await(
        db: &RoverDb,
        expr: &PsiNode<RsExpr>,
        original_function: &PsiNode<RsFunction>,
        file_editor: &mut SyntaxEditor,
    ) -> Option<PsiNode<RsExpr>> {
        todo!()
    }

    fn preprocess_function(
        db: &RoverDb,
        function_call: &PsiNode<RsExpr>,
        original_function: &PsiNode<RsFunction>,
    ) -> PsiNode<RsFunction> {
        todo!()
    }

    /// See `test name conflict of parameter name with outer scope`.
    fn rename_parameters_if_necessary(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
        get_fresh_name: &mut dyn FnMut(&str) -> Option<String>,
        editor: &mut SyntaxEditor,
    ) {
        todo!()
    }

    fn rename_top_level_declarations_if_necessary(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
        get_fresh_name: &mut dyn FnMut(&str) -> Option<String>,
        editor: &mut SyntaxEditor,
    ) {
        todo!()
    }

    fn get_all_visible_bindings_including_containing_let_declaration(
        db: &RoverDb,
        element: &AnyRsElement,
    ) -> FxHashSet<String> {
        todo!()
    }

    /// `Foo { field }` to `Foo { field: field }`
    fn expand_struct_literal_fields_shorthand(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
        editor: &mut SyntaxEditor,
    ) {
        todo!()
    }

    /// `Foo { field: field }` to `Foo { field }`
    fn collapse_struct_literal_fields_shorthand(&self, db: &RoverDb, editor: &mut SyntaxEditor) {
        todo!()
    }

    /// ```text
    /// impl Foo {
    ///     fn foo() {
    ///         Self::bar();
    ///     }   ~~~~ replaces with `Foo::bar();`
    ///     ...
    /// }
    /// ```
    fn replace_self_with_actual_type(&self, db: &RoverDb, editor: &mut SyntaxEditor) {
        todo!()
    }
}

struct InsertFunctionBody {
    function_call: PsiNode<RsExpr>,
    function: PsiNode<RsFunction>,
    let_declarations: Vec<RsLetDecl>,
    factory: RsPsiFactory,
    body_statements: Vec<AnyRsElement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Rename {
    inner_declaration: PsiNode<RsPatBinding>,
    new_name: String,
    need_mutable: bool,
}

impl InsertFunctionBody {
    fn new(
        function_call: PsiNode<RsExpr>,
        function: PsiNode<RsFunction>,
        let_declarations: Vec<RsLetDecl>,
    ) -> InsertFunctionBody {
        InsertFunctionBody {
            function_call,
            function,
            let_declarations,
            factory: RsPsiFactory::new(),
            body_statements: Vec::new(),
        }
    }

    fn invoke(&mut self, db: &RoverDb, editor: &mut SyntaxEditor) {
        todo!()
    }

    /// `fn func() { 2 + 2 }`
    fn invoke_if_body_is_single_expression(&self, db: &RoverDb, editor: &mut SyntaxEditor) -> bool {
        todo!()
    }

    fn add_let_declarations_to_function_body(&self, db: &RoverDb, editor: &mut SyntaxEditor) {
        todo!()
    }

    /// `{ ...; func(); ... }`
    fn invoke_if_function_call_is_statement(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
    ) -> bool {
        todo!()
    }

    fn add_semicolon_to_last_statement_if_needed(
        &self,
        db: &RoverDb,
        call_statement: &PsiNode<RsStmt>,
        editor: &mut SyntaxEditor,
    ) {
        todo!()
    }

    /// `func() { ...; return (c, d); }`
    /// `let (a, b) = func();`
    fn invoke_if_function_call_used_in_let_declaration(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
    ) -> bool {
        todo!()
    }

    fn apply_renames(&self, db: &RoverDb, renames: &[Rename], editor: &mut SyntaxEditor) {
        todo!()
    }

    fn find_renames(
        &self,
        db: &RoverDb,
        let_declaration: &PsiNode<RsLetDecl>,
        return_value: &PsiNode<RsExpr>,
    ) -> Option<Vec<Rename>> {
        todo!()
    }

    fn invoke_generic_case(&self, db: &RoverDb, editor: &mut SyntaxEditor) -> bool {
        todo!()
    }

    /// `let _ = || bar(foo());` => `let _ = || { bar(foo()) };`, where `element` is `foo()` and
    /// the result is the new statement `bar(foo())`.
    fn find_or_create_containing_statement(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        editor: &mut SyntaxEditor,
    ) -> Option<PsiNode<RsStmt>> {
        todo!()
    }

    fn wrap_in_block_expr_if_possible(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        editor: &mut SyntaxEditor,
    ) -> Option<PsiNode<RsStmt>> {
        todo!()
    }

    fn wrap_in_block_expr(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
        editor: &mut SyntaxEditor,
    ) -> Option<PsiNode<RsStmt>> {
        todo!()
    }
}

fn match_patterns_and_expressions(
    db: &RoverDb,
    patterns: &[PsiNode<RsPat>],
    expressions: &[PsiNode<RsExpr>],
) -> Vec<(PsiNode<RsPat>, PsiNode<RsExpr>)> {
    todo!()
}

fn match_pattern_and_expression(
    db: &RoverDb,
    pattern: &PsiNode<RsPat>,
    expression: &PsiNode<RsExpr>,
) -> Vec<(PsiNode<RsPat>, PsiNode<RsExpr>)> {
    todo!()
}

fn containing_let_declaration(db: &RoverDb, element: &AnyRsElement) -> Option<PsiNode<RsLetDecl>> {
    todo!()
}

fn is_simple_literal(db: &RoverDb, expr: &PsiNode<RsExpr>, single_use: bool) -> bool {
    todo!()
}

/// The bindings of the `let` declarations directly in `block`, grouped by name.
fn top_level_declarations(
    db: &RoverDb,
    block: &PsiNode<RsBlock>,
) -> IndexMap<String, Vec<PsiNode<RsPatBinding>>> {
    todo!()
}

trait RenameWithUsagesTo {
    fn rename_with_usages_to(
        &self,
        db: &RoverDb,
        name: &str,
        scope: &AnyRsElement,
        editor: &mut SyntaxEditor,
    );
}

impl RenameWithUsagesTo for [PsiNode<RsPatBinding>] {
    fn rename_with_usages_to(
        &self,
        db: &RoverDb,
        name: &str,
        scope: &AnyRsElement,
        editor: &mut SyntaxEditor,
    ) {
        todo!()
    }
}

impl RenameWithUsagesTo for PsiNode<RsPatBinding> {
    fn rename_with_usages_to(
        &self,
        db: &RoverDb,
        name: &str,
        scope: &AnyRsElement,
        editor: &mut SyntaxEditor,
    ) {
        todo!()
    }
}

fn rename_usages(
    db: &RoverDb,
    element: &AnyRsElement,
    name: &str,
    scope: &AnyRsElement,
    editor: &mut SyntaxEditor,
) {
    todo!()
}

fn replace_with_range(
    db: &RoverDb,
    element: &AnyRsElement,
    first: &AnyRsElement,
    last: &AnyRsElement,
    editor: &mut SyntaxEditor,
) {
    todo!()
}

/// `Some(0)?` -> `0`, where `element` is `Some(0)`.
fn unwrap_try_expr_if_possible(
    db: &RoverDb,
    element: &AnyRsElement,
    editor: &mut SyntaxEditor,
) -> AnyRsElement {
    todo!()
}
