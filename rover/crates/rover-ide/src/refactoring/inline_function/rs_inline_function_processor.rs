//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/inlineFunction/RsInlineFunctionProcessor.kt

use std::cmp::Reverse;

use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::dfa::exit_point::ExitPoint;
use rover_core::macros::rs_expanded_element::RsExpandedElement;
use rover_core::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode,
    RsNode, TREE_CONTEXT,
};
use rover_core::psi::ext::{
    AnyRsFunctionOrLambda, PsiElementSyntaxElementExt, RsAbstractableExt, RsAbstractableOwner,
    RsBlockExt, RsElementExt, RsEnumVariantExt, RsExprExt, RsExprRsUnaryExprExt, RsFieldLookupExt,
    RsFunctionExt, RsMacroCallExt, RsNamedElement, RsPathExt, RsRefLikeTypeExt, RsReferenceElement,
    RsReferenceElementBase, RsTypeReferenceExt, UnaryOperator,
};
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::KnownItemsRsElementExt;
use rover_core::resolve::Namespaces;
use rover_core::resolve::ref_::RsReference;
use rover_core::types::{
    ExtensionsPsiElementExt, ExtensionsRsInferenceContextOwnerExt, Substitution,
};
use rover_db::edit::{PsiTransaction, PsiTransactionError, text_diff};
use rover_db::index::SourceRootKind;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsBlockExpr, RsCallExpr, RsConstant, RsDotExpr, RsEnumVariant, RsExpr, RsExprStmt,
    RsFunction, RsLambdaExpr, RsLetDecl, RsMacroBodyIdent, RsMacroCall, RsMatchArm, RsMethodCall,
    RsPat, RsPatBinding, RsPatIdent, RsPath, RsPathExpr, RsRetExpr, RsStmt, RsStructLiteralField,
    RsTryExpr, RsTypeReference, RsUnaryExpr, RsUseSpeck, RsValueParameter, RsWhileExpr,
};
use rover_syntax::green::{GreenNode, RawSyntaxKind};
use rover_syntax::literal::{MacroBraces, RsLitExprExt, RsLiteralKindKind};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_syntax::red::{Direction, SyntaxElement, SyntaxNode, SyntaxToken, TreeOrigin};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::{Indel, TextEdit};
use rustc_hash::FxHashSet;

use crate::fixes::delete_use_speck;
use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::ActionContext;
use crate::framework::hints::FileRange;
use crate::framework::refactoring::{RefactoringConflict, RefactoringContext};
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::refactoring::RsInlineUsageViewDescriptor;
use crate::refactoring::freshen_name;
use crate::refactoring::inline_type_alias::fill_path_with_actual_type;
use crate::refactoring::inline_value::RsInlineValueProcessorExt;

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
        match self {
            CallUsage::FunctionCall { function_call } => {
                let RsExpr::PathExpr(callee) = function_call.syntax_node(db).expr()? else {
                    return None;
                };
                let path = PsiNode::new(callee.path()?);
                Some(path.reference(db)?.advanced_resolve(db)?.subst)
            }
            CallUsage::MethodCall { method_call } => {
                let inference = method_call.inference(db)?;
                Some(inference.get_resolved_method_subst(method_call))
            }
        }
    }
}

/// The text edits committed while inlining one usage.
type AppliedEdits = Vec<(FileId, TextEdit)>;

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
///
/// Every usage is inlined with its own edit, which is committed before the next usage is
/// processed, so nested calls (`foo(foo())`) see the result of inlining the inner call.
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
        let references = match &self.reference {
            Some(reference) if self.inline_this_only => {
                reference_of(db, &reference.element(), &self.original_function)
                    .into_iter()
                    .collect()
            }
            _ => self
                .original_function
                .search_references(db, Some(GlobalSearchScope::Project)),
        };
        let mut usages: Vec<InlineFunctionUsage> = references
            .into_iter()
            .map(|reference| self.create_usage_info(db, reference))
            .collect();
        usages.sort_by_key(|usage| Reverse(usage.reference.element().text_range().start()));
        usages
    }

    fn create_usage_info(
        &self,
        db: &RoverDb,
        reference: Box<dyn RsReference>,
    ) -> InlineFunctionUsage {
        let element = reference.element();
        let use_speck = element.ancestor_or_self::<PsiNode<RsUseSpeck>>(db);
        let function_call = element.cast::<PsiNode<RsPath>>().and_then(|path| {
            let path_expr = path.parent(db)?.cast::<RsPathExpr>()?;
            let call = path_expr.parent(db)?.cast::<RsCallExpr>()?;
            let callee = call.syntax_node(db).expr()?;
            (PsiNode::new(callee).node_key() == path_expr.node_key()).then_some(call)
        });
        let method_call = element
            .cast::<PsiNode<RsMethodCall>>()
            .filter(|method_call| {
                method_call
                    .parent(db)
                    .is_some_and(|parent| parent.kind() == SyntaxKind::DOT_EXPR)
            });
        let kind = if let Some(method_call) = method_call {
            InlineFunctionUsageKind::Call(CallUsage::MethodCall { method_call })
        } else if let Some(function_call) = function_call {
            InlineFunctionUsageKind::Call(CallUsage::FunctionCall { function_call })
        } else if let Some(use_speck) = use_speck {
            InlineFunctionUsageKind::UseSpeck { use_speck }
        } else {
            InlineFunctionUsageKind::Reference
        };
        InlineFunctionUsage { reference, kind }
    }

    pub fn preprocess_usages(
        &self,
        _db: &RoverDb,
        usages: &[InlineFunctionUsage],
    ) -> Vec<RefactoringConflict> {
        let mut conflicts = Vec::new();
        for usage in usages {
            if self.remove_definition && matches!(usage.kind, InlineFunctionUsageKind::Reference) {
                let element = usage.reference.element();
                let message = "Cannot inline function reference";
                conflicts.push(match element.psi().file_id() {
                    Some(file_id) => RefactoringConflict::at(
                        message,
                        FileRange {
                            file_id,
                            range: element.text_range(),
                        },
                    ),
                    None => RefactoringConflict::new(message),
                });
            }
        }
        conflicts
    }

    pub fn perform_refactoring(
        &self,
        db: &RoverDb,
        usages: &[InlineFunctionUsage],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        let mut original = Some(self.original_function.clone());
        let mut original_position = TrackedRange::of(&self.original_function);
        let mut positions: Vec<Option<TrackedRange>> = usages
            .iter()
            .map(|usage| TrackedRange::of(&usage.reference.element()))
            .collect();
        let mut edited_files = FxHashSet::default();
        let mut changed = ChangedRanges::default();
        let mut handled = 0;
        for (index, usage) in usages.iter().enumerate() {
            if original_position
                .as_ref()
                .is_some_and(|position| edited_files.contains(&position.file_id))
            {
                original = original_position
                    .as_ref()
                    .and_then(|position| position.locate(db))
                    .and_then(|node| PsiNode::new(RsNode::from(node)).cast::<RsFunction>());
            }
            let Some(original) = original.clone() else {
                break;
            };
            let relocated;
            let usage = match &positions[index] {
                Some(position) if edited_files.contains(&position.file_id) => {
                    relocated = position
                        .locate(db)
                        .and_then(|node| {
                            AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(node)))
                        })
                        .and_then(|element| reference_of(db, &element, &original))
                        .map(|reference| self.create_usage_info(db, reference));
                    match &relocated {
                        Some(usage) => usage,
                        None => continue,
                    }
                }
                Some(_) => usage,
                None => continue,
            };
            let function = self.preprocess_function(db, &original);
            let mut applied = AppliedEdits::new();
            if self.handle_usage(db, usage, &original, &function, transaction, &mut applied)? {
                handled += 1;
            }
            for (file_id, edit) in &applied {
                edited_files.insert(*file_id);
                changed.add(*file_id, edit);
                for position in &mut positions[index + 1..] {
                    *position = position.take().and_then(|it| it.map(*file_id, edit));
                }
                original_position = original_position
                    .take()
                    .and_then(|it| it.map(*file_id, edit));
            }
        }

        if self.remove_definition && handled == usages.len() {
            let original = match &original_position {
                Some(position) if edited_files.contains(&position.file_id) => position
                    .locate(db)
                    .and_then(|node| PsiNode::new(RsNode::from(node)).cast::<RsFunction>()),
                Some(_) => Some(self.original_function.clone()),
                None => None,
            };
            if let Some(original) = original {
                let root = original.syntax(db).root();
                if let Some(file_id) = root.file_id() {
                    let mut editor = SyntaxEditor::new(root);
                    original.delete_with_previous_whitespace(db, &mut editor);
                    let mut applied = AppliedEdits::new();
                    let edit = editor.finish()?.text_edit;
                    commit_edits(db, transaction, vec![(file_id, edit)], &mut applied)?;
                    for (file_id, edit) in &applied {
                        changed.add(*file_id, edit);
                    }
                }
            }
        }
        changed.reformat(db, transaction)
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

    /// Inlines `usage` and commits the edits, which are recorded in `applied`. Returns whether
    /// the usage was inlined.
    fn handle_usage(
        &self,
        db: &RoverDb,
        usage: &InlineFunctionUsage,
        original_function: &PsiNode<RsFunction>,
        function: &PsiNode<RsFunction>,
        transaction: &mut PsiTransaction,
        applied: &mut AppliedEdits,
    ) -> Result<bool, PsiTransactionError> {
        match &usage.kind {
            InlineFunctionUsageKind::Reference => Ok(false),
            InlineFunctionUsageKind::UseSpeck { use_speck } => {
                // Deleting the speck commits intermediate edits, so it runs in `transaction`.
                let Some(file_id) = use_speck.psi().file_id() else {
                    return Ok(false);
                };
                let text_before = db.file_text(file_id);
                let mut ctx = ActionContext::new(db);
                std::mem::swap(&mut ctx.transaction, transaction);
                delete_use_speck(&mut ctx, use_speck);
                let committed = ctx.commit();
                std::mem::swap(&mut ctx.transaction, transaction);
                committed?;
                if let (Some(before), Some(after)) = (text_before, db.file_text(file_id)) {
                    let edit = text_diff(&before, &after);
                    if !edit.is_empty() {
                        applied.push((file_id, edit));
                    }
                }
                Ok(true)
            }
            InlineFunctionUsageKind::Call(call) => {
                let root = usage.reference.element().syntax(db).root();
                let Some(file_id) = root.file_id() else {
                    return Ok(false);
                };
                let mut editor = SyntaxEditor::new(root);
                if !self.inline_call_usage(db, call, original_function, function, &mut editor) {
                    return Ok(false);
                }
                let edit = editor.finish()?;
                commit_edits(db, transaction, vec![(file_id, edit.text_edit)], applied)?;
                Ok(true)
            }
        }
    }

    fn inline_call_usage(
        &self,
        db: &RoverDb,
        usage: &CallUsage,
        original_function: &PsiNode<RsFunction>,
        function: &PsiNode<RsFunction>,
        file_editor: &mut SyntaxEditor,
    ) -> bool {
        let arguments = match usage {
            CallUsage::FunctionCall { function_call } => function_call
                .syntax_node(db)
                .value_argument_list()
                .into_iter()
                .flat_map(|list| list.expr_list())
                .map(PsiNode::new)
                .collect(),
            CallUsage::MethodCall { method_call } => {
                match self.get_arguments_of_method_call(db, method_call, function) {
                    Some(arguments) => arguments,
                    None => return false,
                }
            }
        };
        let Some(inline) = InlineSingleUsage::new(
            db,
            arguments,
            usage.clone(),
            original_function.clone(),
            function.clone(),
        ) else {
            return false;
        };
        inline.invoke(db, file_editor)
    }

    /// `self.foo(arg1, arg2)` -> [`&self`, `arg1`, `arg2`]
    fn get_arguments_of_method_call(
        &self,
        db: &RoverDb,
        method_call: &PsiNode<RsMethodCall>,
        function: &PsiNode<RsFunction>,
    ) -> Option<Vec<PsiNode<RsExpr>>> {
        let dot_expr = method_call.parent(db)?.cast::<RsDotExpr>()?;
        let receiver = dot_expr.syntax_node(db).expr()?;
        let callee = if is_first_parameter_reference(db, function) {
            // https://doc.rust-lang.org/book/ch05-03-method-syntax.html#wheres-the---operator
            let text = receiver.syntax().text();
            let ref_text = match receiver {
                RsExpr::BinaryExpr(_) | RsExpr::CastExpr(_) => format!("&({text})"),
                _ => format!("&{text}"),
            };
            self.factory.create_expression(&ref_text)
        } else {
            receiver
        };
        let mut arguments = vec![PsiNode::new(callee)];
        arguments.extend(
            method_call
                .syntax_node(db)
                .value_argument_list()
                .into_iter()
                .flat_map(|list| list.expr_list())
                .map(PsiNode::new),
        );
        Some(arguments)
    }

    fn preprocess_function(
        &self,
        db: &RoverDb,
        original_function: &PsiNode<RsFunction>,
    ) -> PsiNode<RsFunction> {
        let function = copy_function(db, original_function);
        let mut editor = SyntaxEditor::new(function.syntax(db));
        self.replace_self_parameter(db, &function, &mut editor);
        let function = finish_copy(db, editor, &function);
        let mut editor = SyntaxEditor::new(function.syntax(db));
        self.replace_return_with_tail_expr(db, &function, &mut editor);
        finish_copy(db, editor, &function)
    }

    /// `fn foo(&self, a: i32)` to `fn foo(self1: &Self, a: i32)`
    fn replace_self_parameter(
        &self,
        db: &RoverDb,
        method: &PsiNode<RsFunction>,
        editor: &mut SyntaxEditor,
    ) {
        let Some(self_parameter) = method
            .syntax_node(db)
            .value_parameter_list()
            .and_then(|list| list.self_parameter())
        else {
            return;
        };

        let existing_names = named_descendant_names(db, method);
        let new_name = freshen_name("self", &existing_names);
        let element = AnyRsElement::from(PsiNode::new(self_parameter.clone()));
        rename_usages(
            db,
            &element,
            &new_name,
            &AnyRsElement::from(method.clone()),
            editor,
        );

        let ref_ = if self_parameter.and().is_some() {
            "&"
        } else {
            ""
        };
        let self_type = self_parameter
            .type_reference()
            .map_or_else(|| format!("{ref_}Self"), |type_| type_.syntax().text());
        let new_parameter = self
            .factory
            .create_method_param(&format!("{new_name}: {self_type}"));
        editor.replace(self_parameter.syntax().clone(), new_parameter);
    }

    fn replace_return_with_tail_expr(
        &self,
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
        editor: &mut SyntaxEditor,
    ) {
        let Some(block) = function.block(db) else {
            return;
        };
        let Some(RsStmt::ExprStmt(last_statement)) = block.syntax_node(db).stmt_list().last()
        else {
            return;
        };
        let Some(RsExpr::RetExpr(return_expr)) = last_statement.expr() else {
            return;
        };
        let Some(return_value) = return_expr.expr() else {
            return;
        };
        if let Some(semicolon) = last_statement.semicolon() {
            editor.delete(semicolon);
        }
        editor.replace(return_expr.syntax().clone(), return_value.syntax().clone());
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
        let reference_element = self.reference.as_ref().map(|reference| reference.element());
        if self.inline_this_only {
            return reference_element.into_iter().collect();
        }
        if is_writable(db, &self.original_function) {
            return reference_element
                .into_iter()
                .chain([AnyRsElement::from(self.original_function.clone())])
                .collect();
        }
        Vec::new()
    }

    pub fn does_function_have_multiple_returns(db: &RoverDb, fn_: &PsiNode<RsFunction>) -> bool {
        let mut exit_points = Vec::new();
        let function = AnyRsFunctionOrLambda::Function(fn_.clone());
        ExitPoint::process_rs_function_or_lambda(db, &function, &mut |exit_point| {
            if !matches!(exit_point, ExitPoint::TryExpr { .. }) {
                exit_points.push(exit_point);
            }
        });
        exit_points.len() > 1
            && exit_points[..exit_points.len() - 1]
                .iter()
                .any(|it| matches!(it, ExitPoint::Return { .. }))
    }

    pub fn is_function_recursive(db: &RoverDb, fn_: &PsiNode<RsFunction>) -> bool {
        let key = fn_.node_key();
        fn_.descendants_of_type::<PsiNode<RsPath>>(db)
            .iter()
            .any(|path| {
                path.reference(db)
                    .and_then(|reference| reference.resolve(db))
                    .is_some_and(|resolved| resolved.node_key() == key)
            })
    }

    /// Whether inlining `fn_` at `element` would put statements into a `while` loop condition.
    pub fn check_if_loop_condition(
        db: &RoverDb,
        fn_: &PsiNode<RsFunction>,
        element: &AnyRsElement,
    ) -> bool {
        let Some(block) = fn_.block(db) else {
            return false;
        };
        let stmts_and_tail_expr = block.expanded_stmts_and_tail_expr(db);
        let (statements, tail_expr) = &*stmts_and_tail_expr;
        let has_statements = match tail_expr {
            None => {
                statements.len() > 1
                    || statements.len() == 1
                        && statements[0]
                            .descendants_of_type::<PsiNode<RsRetExpr>>(db)
                            .is_empty()
            }
            Some(_) => !statements.is_empty(),
        };
        has_statements
            && element
                .ancestor_or_self::<PsiNode<RsWhileExpr>>(db)
                .is_some()
    }
}

fn is_first_parameter_reference(db: &RoverDb, function: &PsiNode<RsFunction>) -> bool {
    let Some(parameters) = function.syntax_node(db).value_parameter_list() else {
        return false;
    };
    let Some(first_parameter) = parameters.value_parameter_list().next() else {
        return false;
    };
    match first_parameter.type_reference() {
        Some(RsTypeReference::RefLikeType(type_)) => PsiNode::new(type_).is_ref(db),
        _ => false,
    }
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
    ) -> Option<InlineSingleUsage> {
        let function_call =
            InlineSingleUsage::prepare_function_call(db, &usage, &original_function)?;
        let function = InlineSingleUsage::preprocess_function(db, &function_call, &function);
        Some(InlineSingleUsage {
            arguments,
            usage,
            original_function,
            function_call,
            factory: RsPsiFactory::new(),
            function,
        })
    }

    /// Records the inlining in `file_editor`. The function copy is edited in phases, each
    /// building a new copy, so that every phase resolves names in the result of the previous
    /// one.
    fn invoke(mut self, db: &RoverDb, file_editor: &mut SyntaxEditor) -> bool {
        let Some(parameters_and_arguments) = self.match_parameters_and_arguments(db) else {
            return false;
        };
        let mut editor = SyntaxEditor::new(self.function.syntax(db));
        let let_declarations = self.substitute_parameters_in_function_body(
            db,
            &parameters_and_arguments,
            &mut editor,
            file_editor,
        );
        self.function = finish_copy(db, editor, &self.function);

        let mut editor = SyntaxEditor::new(self.function.syntax(db));
        self.collapse_struct_literal_fields_shorthand(db, &mut editor);
        self.replace_self_with_actual_type(db, &mut editor);
        self.function = finish_copy(db, editor, &self.function);

        InsertFunctionBody::new(self.function_call, self.function, let_declarations)
            .invoke(db, file_editor);
        true
    }

    fn match_parameters_and_arguments(
        &self,
        db: &RoverDb,
    ) -> Option<Vec<(PsiNode<RsPat>, PsiNode<RsExpr>)>> {
        let parameter_list = self.function.syntax_node(db).value_parameter_list()?;
        if parameter_list.variadic().is_some() {
            return None;
        }
        let parameters = parameter_list
            .value_parameter_list()
            .map(|parameter| parameter.pat().map(PsiNode::new))
            .collect::<Option<Vec<_>>>()?;
        if parameters.len() != self.arguments.len() {
            return None;
        }
        Some(match_patterns_and_expressions(
            db,
            &parameters,
            &self.arguments,
        ))
    }

    fn substitute_parameters_in_function_body(
        &self,
        db: &RoverDb,
        parameters_and_arguments: &[(PsiNode<RsPat>, PsiNode<RsExpr>)],
        editor: &mut SyntaxEditor,
        file_editor: &mut SyntaxEditor,
    ) -> Vec<RsLetDecl> {
        let mut let_declarations = Vec::new();
        for (parameter, argument) in parameters_and_arguments {
            if self.try_substitute_parameter_directly(db, parameter, argument, editor, file_editor)
            {
                continue;
            }
            let text = format!("let {} = {};", parameter.text(db), argument.text(db));
            if let RsStmt::LetDecl(let_declaration) = self.factory.create_statement(&text) {
                let_declarations.push(let_declaration);
            }
        }
        let_declarations
    }

    fn try_substitute_parameter_directly(
        &self,
        db: &RoverDb,
        parameter: &PsiNode<RsPat>,
        argument: &PsiNode<RsExpr>,
        editor: &mut SyntaxEditor,
        file_editor: &mut SyntaxEditor,
    ) -> bool {
        let RsPat::PatIdent(pat_ident) = parameter.syntax_node(db) else {
            return false;
        };
        let Some(pat_binding) = pat_ident.pat_binding() else {
            return false;
        };
        let binding_mode = pat_binding.binding_mode();
        if binding_mode.as_ref().and_then(|mode| mode.ref_()).is_some() {
            return false;
        }
        let parameter_is_mut = binding_mode.and_then(|mode| mode.mut_()).is_some();

        let target = AnyRsElement::from(PsiNode::new(pat_binding));
        let usages = local_references(db, &target, &self.function.syntax(db));
        if usages.is_empty() && !argument.has_side_effects(db) {
            return true;
        }
        if self.try_substitute_variable(
            db,
            &usages,
            parameter_is_mut,
            argument,
            editor,
            file_editor,
        ) {
            return true;
        }
        !parameter_is_mut && self.try_substitute_simple_literal(db, argument, &usages, editor)
    }

    fn try_substitute_simple_literal(
        &self,
        db: &RoverDb,
        argument: &PsiNode<RsExpr>,
        usages: &[AnyRsElement],
        editor: &mut SyntaxEditor,
    ) -> bool {
        if !is_simple_literal(db, argument, usages.len() == 1) {
            return false;
        }
        let Some(usages_exprs) = usages
            .iter()
            .map(|usage| usage.parent(db)?.cast::<RsPathExpr>())
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        for usage in usages_exprs {
            usage.replace_with_adding_parentheses(db, editor, argument, &self.factory);
        }
        true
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
        let Some(argument) = self.parse_expr_as_variable_argument(db, argument_expr) else {
            return false;
        };
        let has_name_conflict = parameter_usages.iter().any(|usage| {
            usage
                .get_local_variable_visible_bindings(db)
                .contains_key(&argument.name)
        });
        if has_name_conflict {
            return false;
        }

        match argument.type_ {
            VariableArgumentType::Plain => self.substitute_variable_passed_by_value(
                db,
                &argument,
                parameter_usages,
                parameter_is_mut,
                editor,
                file_editor,
            ),
            VariableArgumentType::Ref => {
                if parameter_is_mut {
                    return false;
                }
                self.substitute_variable_passed_by_reference(
                    db,
                    &argument,
                    argument_expr,
                    parameter_usages,
                    editor,
                )
            }
        }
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
        if parameter_is_mut && !self.try_make_declaration_mutable(db, &argument.path, file_editor) {
            return false;
        }
        for usage in parameter_usages {
            match usage.kind() {
                SyntaxKind::PATH => editor.replace(usage.syntax(db), argument.path.syntax(db)),
                SyntaxKind::MACRO_BODY_IDENT => {
                    let Some(identifier) = usage
                        .cast::<PsiNode<RsMacroBodyIdent>>()
                        .and_then(|ident| ident.syntax_node(db).identifier())
                    else {
                        continue;
                    };
                    editor.replace(identifier, self.factory.create_identifier(&argument.name));
                }
                _ => continue,
            }
        }
        true
    }

    fn substitute_variable_passed_by_reference(
        &self,
        db: &RoverDb,
        argument: &VariableArgumentInfo,
        argument_expr: &PsiNode<RsExpr>,
        parameter_usages: &[AnyRsElement],
        editor: &mut SyntaxEditor,
    ) -> bool {
        let Some(parameter_usages_exprs) = parameter_usages
            .iter()
            .map(|usage| usage.parent(db)?.cast::<RsPathExpr>())
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        for usage in parameter_usages_exprs {
            let usage = usage.syntax_node(db);
            let parent = usage.syntax().parent();
            let is_operand_of =
                |expr: Option<RsExpr>| expr.is_some_and(|expr| expr.syntax() == usage.syntax());
            // `parameter.method()` or `parameter.field`
            let is_method_or_field = parent
                .clone()
                .and_then(RsDotExpr::cast)
                .is_some_and(|dot_expr| is_operand_of(dot_expr.expr()));
            // `parameter()`
            let is_call_expr = parent
                .clone()
                .and_then(RsCallExpr::cast)
                .is_some_and(|call| is_operand_of(call.expr()));
            let dereference = parent.and_then(RsUnaryExpr::cast).filter(|unary| {
                PsiNode::new(unary.clone()).operator_type(db) == UnaryOperator::Deref
            });
            if is_method_or_field || is_call_expr {
                if let Some(path) = usage.path() {
                    editor.replace(path.syntax().clone(), argument.path.syntax(db));
                }
            } else if let Some(dereference) = dereference {
                // `*(&mut a) = ...`; equivalent to `a = ...;`
                let replacement = self.factory.create_expression(&argument.name);
                editor.replace(dereference.syntax().clone(), replacement.syntax().clone());
            } else {
                editor.replace(usage.syntax().clone(), argument_expr.syntax(db));
            }
        }
        true
    }

    /// `func(a);`         RsPathExpr
    /// `func(&a);`        RsUnaryExpr -> RsPathExpr
    /// `func(&mut a);`    RsUnaryExpr -> RsPathExpr
    fn parse_expr_as_variable_argument(
        &self,
        db: &RoverDb,
        argument: &PsiNode<RsExpr>,
    ) -> Option<VariableArgumentInfo> {
        let path_expr = argument.unwrap_reference(db).cast::<RsPathExpr>()?;
        let path = path_expr.syntax_node(db).path()?;
        let type_ = if argument.kind() == SyntaxKind::PATH_EXPR {
            VariableArgumentType::Plain
        } else {
            VariableArgumentType::Ref
        };
        if path.path().is_some() {
            return None;
        }
        let path = PsiNode::new(path);
        let name = RsReferenceElementBase::reference_name(&path, db)?;
        Some(VariableArgumentInfo {
            path,
            name: name.to_string(),
            type_,
        })
    }

    /// See `test substitute plain variable argument to mut parameter`.
    fn try_make_declaration_mutable(
        &self,
        db: &RoverDb,
        argument: &PsiNode<RsPath>,
        file_editor: &mut SyntaxEditor,
    ) -> bool {
        let Some(declaration) = argument
            .reference(db)
            .and_then(|reference| reference.resolve(db))
            .and_then(|it| it.cast::<PsiNode<RsPatBinding>>())
        else {
            return false;
        };
        if !self.is_last_usage_of_declaration(db, &declaration, argument) {
            return false;
        }
        let declaration_ast = declaration.syntax_node(db);
        if declaration_ast
            .binding_mode()
            .and_then(|mode| mode.mut_())
            .is_some()
        {
            return true;
        }
        let Some(name) = declaration_ast.identifier() else {
            return false;
        };
        make_binding_mutable(db, &declaration, name.text(), file_editor);
        true
    }

    fn is_last_usage_of_declaration(
        &self,
        db: &RoverDb,
        declaration: &PsiNode<RsPatBinding>,
        usage: &PsiNode<RsPath>,
    ) -> bool {
        let Some(scope) = usage.ancestor_strict::<PsiNode<RsFunction>>(db) else {
            return false;
        };
        if declaration
            .ancestor_strict::<PsiNode<RsFunction>>(db)
            .as_ref()
            != Some(&scope)
        {
            return false;
        }

        let Some(liveness) = AnyRsInferenceContextOwner::Function(scope).liveness(db) else {
            return false;
        };
        let Some(declaration_last_usages) = liveness.last_usages.get(declaration) else {
            return false;
        };
        declaration_last_usages.iter().any(|it| {
            it.cast::<PsiNode<RsPathExpr>>()
                .and_then(|path_expr| path_expr.syntax_node(db).path())
                .is_some_and(|path| PsiNode::new(path) == *usage)
        })
    }

    fn prepare_function_call(
        db: &RoverDb,
        usage: &CallUsage,
        original_function: &PsiNode<RsFunction>,
    ) -> Option<PsiNode<RsExpr>> {
        let function_call = match usage {
            CallUsage::FunctionCall { function_call } => function_call.cast::<RsExpr>()?,
            CallUsage::MethodCall { method_call } => method_call
                .parent(db)?
                .cast::<RsDotExpr>()?
                .cast::<RsExpr>()?,
        };
        Some(
            InlineSingleUsage::unwrap_await(db, &function_call, original_function)
                .unwrap_or(function_call),
        )
    }

    /// `foo().await` -> `foo()`, where `expr` is `foo()`.
    ///
    /// Returns the whole `foo().await`: replacing it with the function body is the same as
    /// replacing `foo()` once the `.await` is removed.
    fn unwrap_await(
        db: &RoverDb,
        expr: &PsiNode<RsExpr>,
        original_function: &PsiNode<RsFunction>,
    ) -> Option<PsiNode<RsExpr>> {
        if !original_function.is_async(db) {
            return None;
        }
        let parent = expr.parent(db)?.cast::<RsDotExpr>()?;
        let field_lookup = parent.syntax_node(db).field_lookup()?;
        if !PsiNode::new(field_lookup).is_async(db) {
            return None;
        }
        parent.cast::<RsExpr>()
    }

    fn preprocess_function(
        db: &RoverDb,
        function_call: &PsiNode<RsExpr>,
        original_function: &PsiNode<RsFunction>,
    ) -> PsiNode<RsFunction> {
        let outer_scope_names =
            InlineSingleUsage::get_all_visible_bindings_including_containing_let_declaration(
                db,
                function_call,
            );
        let function_names = named_descendant_names(db, original_function);
        let mut used_names: FxHashSet<String> =
            outer_scope_names.union(&function_names).cloned().collect();
        let mut get_fresh_name = |name: &str| {
            if !outer_scope_names.contains(name) {
                return None;
            }
            let fresh_name = freshen_name(name, &used_names);
            used_names.insert(fresh_name.clone());
            Some(fresh_name)
        };

        let function = copy_function(db, original_function);
        let mut editor = SyntaxEditor::new(function.syntax(db));
        InlineSingleUsage::expand_struct_literal_fields_shorthand(db, &function, &mut editor);
        let function = finish_copy(db, editor, &function);

        let mut editor = SyntaxEditor::new(function.syntax(db));
        InlineSingleUsage::rename_parameters_if_necessary(
            db,
            &function,
            &mut get_fresh_name,
            &mut editor,
        );
        InlineSingleUsage::rename_top_level_declarations_if_necessary(
            db,
            &function,
            &mut get_fresh_name,
            &mut editor,
        );
        finish_copy(db, editor, &function)
    }

    /// See `test name conflict of parameter name with outer scope`.
    fn rename_parameters_if_necessary(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
        get_fresh_name: &mut dyn FnMut(&str) -> Option<String>,
        editor: &mut SyntaxEditor,
    ) {
        let Some(parameters) = function.syntax_node(db).value_parameter_list() else {
            return;
        };
        let scope = AnyRsElement::from(function.clone());
        for pat_ident in parameters
            .syntax()
            .descendants()
            .filter_map(RsPatIdent::cast)
        {
            let Some(pat_binding) = pat_ident.pat_binding().map(PsiNode::new) else {
                continue;
            };
            let Some(pat_name) = RsReferenceElementBase::reference_name(&pat_binding, db) else {
                continue;
            };
            let Some(fresh_name) = get_fresh_name(&pat_name) else {
                continue;
            };
            pat_binding.rename_with_usages_to(db, &fresh_name, &scope, editor);
        }
    }

    fn rename_top_level_declarations_if_necessary(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
        get_fresh_name: &mut dyn FnMut(&str) -> Option<String>,
        editor: &mut SyntaxEditor,
    ) {
        let Some(block) = function.block(db) else {
            return;
        };
        let scope = AnyRsElement::from(function.clone());
        for (name, declarations) in top_level_declarations(db, &block) {
            let Some(fresh_name) = get_fresh_name(&name) else {
                continue;
            };
            declarations
                .as_slice()
                .rename_with_usages_to(db, &fresh_name, &scope, editor);
        }
    }

    fn get_all_visible_bindings_including_containing_let_declaration(
        db: &RoverDb,
        element: &PsiNode<RsExpr>,
    ) -> FxHashSet<String> {
        let declaration_names: Vec<String> = element
            .ancestor_strict::<PsiNode<RsLetDecl>>(db)
            .and_then(|declaration| declaration.syntax_node(db).pat())
            .map(|pat| {
                pat.syntax()
                    .descendants()
                    .skip(1)
                    .filter_map(RsPatBinding::cast)
                    .filter_map(|binding| {
                        RsReferenceElementBase::reference_name(&PsiNode::new(binding), db)
                    })
                    .map(|name| name.to_string())
                    .collect()
            })
            .unwrap_or_default();
        let mut names = element.get_all_visible_bindings(db);
        names.extend(declaration_names);
        names
    }

    /// `Foo { field }` to `Foo { field: field }`
    fn expand_struct_literal_fields_shorthand(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
        editor: &mut SyntaxEditor,
    ) {
        let factory = RsPsiFactory::new();
        for field in function
            .syntax(db)
            .descendants()
            .filter_map(RsStructLiteralField::cast)
        {
            if field.colon().is_some() {
                continue;
            }
            let Some(identifier) = field.identifier() else {
                continue;
            };
            editor.append_child(field.syntax(), factory.create_colon());
            editor.append_child(field.syntax(), factory.create_whitespace(" "));
            let expr = factory.create_expression(identifier.text());
            editor.append_child(field.syntax(), expr.syntax().clone());
        }
    }

    /// `Foo { field: field }` to `Foo { field }`
    fn collapse_struct_literal_fields_shorthand(&self, db: &RoverDb, editor: &mut SyntaxEditor) {
        for field in self
            .function
            .syntax(db)
            .descendants()
            .filter_map(RsStructLiteralField::cast)
        {
            let Some(identifier) = field.identifier() else {
                continue;
            };
            let (Some(colon), Some(expr)) = (field.colon(), field.expr()) else {
                continue;
            };
            if identifier.text() == expr.syntax().text() {
                editor.delete_all(
                    SyntaxElement::from(colon)..=SyntaxElement::from(expr.syntax().clone()),
                );
            }
        }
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
        // Don't replace `Self` if it can be resolved to same type
        if let Some(context) = AnyRsElement::from_psi_node(self.function_call.psi()) {
            let name = self.function.name(db).unwrap_or_default();
            let path = RsCodeFragmentFactory::new(db).create_path(
                &format!("Self::{name}"),
                &context,
                PathParsingMode::Type,
                Namespaces::VALUES,
            );
            let resolved = path
                .and_then(|path| path.reference(db))
                .and_then(|reference| reference.resolve(db));
            if resolved.is_some_and(|it| it.node_key() == self.original_function.node_key()) {
                return;
            }
        }

        let Some(block) = self.function.block(db) else {
            return;
        };
        let paths: Vec<PsiNode<RsPath>> = block
            .descendants_of_type::<PsiNode<RsPath>>(db)
            .into_iter()
            .filter(|path| !path.has_colon_colon(db) && path.syntax_node(db).cself().is_some())
            .collect();
        if paths.is_empty() {
            return;
        }

        let RsAbstractableOwner::Impl { impl_, .. } = self.function.owner(db) else {
            return;
        };
        let Some(type_reference) = impl_.type_reference(db) else {
            return;
        };
        let Some(substitution) = self.usage.get_substitution(db) else {
            return;
        };
        for path in paths {
            fill_path_with_actual_type(db, editor, &path, &type_reference, &substitution);
        }
    }
}

/// Edits of the function copy are recorded in the same editor as the edits of the file: the
/// statements of the copy inserted into the file carry them along.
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
        let Some(function_body) = self.function.block(db) else {
            return;
        };
        let function_body = function_body.syntax_node(db);
        let next = function_body
            .lbrace()
            .and_then(|lbrace| SyntaxElement::from(lbrace).get_next_non_comment_sibling());
        if next.is_some() && next == function_body.rbrace().map(SyntaxElement::from) {
            if let Some(statement) = self
                .function_call
                .parent(db)
                .filter(|it| it.kind() == SyntaxKind::EXPR_STMT)
            {
                editor.delete(statement.syntax(db));
            }
            return;
        }

        self.add_let_declarations_to_function_body(db);
        let Some(function_body) = self.function.block(db) else {
            return;
        };
        self.body_statements = function_body.stmts_and_macros(db);
        if self.body_statements.is_empty() {
            return;
        }

        let _ = self.invoke_if_body_is_single_expression(db, editor)
            || self.invoke_if_function_call_is_statement(db, editor)
            || self.invoke_if_function_call_used_in_let_declaration(db, editor)
            || self.invoke_generic_case(db, editor);
    }

    /// `fn func() { 2 + 2 }`
    fn invoke_if_body_is_single_expression(&self, db: &RoverDb, editor: &mut SyntaxEditor) -> bool {
        if !self.let_declarations.is_empty() {
            return false;
        }
        let [statement] = self.body_statements.as_slice() else {
            return false;
        };
        let Some(statement) = statement.cast::<PsiNode<RsExprStmt>>() else {
            return false;
        };
        let statement = statement.syntax_node(db);
        if statement.semicolon().is_some() || statement.syntax().text().contains('\n') {
            return false;
        }
        let Some(expr) = statement.expr() else {
            return false;
        };

        let function_call = self.function_call.syntax(db);
        self.function_call.replace_with_adding_parentheses(
            db,
            editor,
            &PsiNode::new(expr.clone()),
            &self.factory,
        );
        unwrap_try_expr_if_possible(db, &function_call, expr.syntax(), editor);
        true
    }

    /// Adds the let declarations of the arguments at the beginning of the function body.
    fn add_let_declarations_to_function_body(&mut self, db: &RoverDb) {
        if self.let_declarations.is_empty() {
            return;
        }
        let Some(block) = self.function.block(db) else {
            return;
        };
        let Some(first_statement) = block
            .syntax_node(db)
            .lbrace()
            .and_then(|lbrace| SyntaxElement::from(lbrace).get_next_non_comment_sibling())
        else {
            return;
        };
        // PSI post formatting sometimes doesn't work properly without it
        let indent = first_statement
            .prev_sibling_or_token()
            .and_then(SyntaxElement::into_token)
            .filter(|token| token.kind() == SyntaxKind::WHITE_SPACE.raw())
            .map(|whitespace| text_after_last_newline(whitespace.text()).to_owned())
            .unwrap_or_default();
        let mut new_elements = Vec::new();
        for let_declaration in &self.let_declarations {
            new_elements.push(SyntaxElement::from(let_declaration.syntax().clone()));
            new_elements.push(
                self.factory
                    .create_whitespace(&format!("\n{indent}"))
                    .into(),
            );
        }
        let mut editor = SyntaxEditor::new(self.function.syntax(db));
        editor.insert_all_before(first_statement, new_elements);
        self.function = finish_copy(db, editor, &self.function);
    }

    /// `{ ...; func(); ... }`
    fn invoke_if_function_call_is_statement(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
    ) -> bool {
        let function_call = self.function_call.syntax(db);
        let call_statement =
            function_call
                .parent()
                .and_then(RsExprStmt::cast)
                .filter(|statement| {
                    statement
                        .syntax()
                        .parent()
                        .is_some_and(|parent| parent.kind() == SyntaxKind::BLOCK.raw())
                });
        let (call_statement, has_semicolon) = match call_statement {
            Some(statement) => (statement.syntax().clone(), statement.semicolon().is_some()),
            None => match self.wrap_in_block_expr_if_possible(&function_call, editor) {
                Some(statement) => (statement, false),
                None => return false,
            },
        };
        self.add_semicolon_to_last_statement_if_needed(db, has_semicolon, editor);
        let (first, last) = self.body_range(db, self.body_statements.len());
        replace_with_range(&call_statement, &first, &last, editor);
        true
    }

    /// `call_statement_has_semicolon` tells whether the statement of the function call ends
    /// with a semicolon.
    fn add_semicolon_to_last_statement_if_needed(
        &self,
        db: &RoverDb,
        call_statement_has_semicolon: bool,
        editor: &mut SyntaxEditor,
    ) {
        let Some(last_statement) = self.body_statements.last() else {
            return;
        };
        let last_statement_syntax = last_statement.syntax(db);
        let last_statement_need_semicolon =
            if let Some(statement) = RsStmt::cast(last_statement_syntax.clone()) {
                match statement {
                    RsStmt::ExprStmt(statement) => statement.semicolon().is_none(),
                    RsStmt::LetDecl(statement) => statement.semicolon().is_none(),
                    RsStmt::EmptyStmt(statement) => statement.semicolon().is_none(),
                }
            } else if let Some(macro_call) = last_statement.cast::<PsiNode<RsMacroCall>>() {
                macro_call.syntax_node(db).semicolon().is_none()
                    && macro_call.braces_kind(db) != Some(MacroBraces::Braces)
            } else {
                false
            };
        let has_ret_type = self.function.syntax_node(db).ret_type().is_some();
        if has_ret_type && call_statement_has_semicolon && last_statement_need_semicolon {
            editor.append_child(&last_statement_syntax, self.factory.create_semicolon());
        }
    }

    /// `func() { ...; return (c, d); }`
    /// `let (a, b) = func();`
    fn invoke_if_function_call_used_in_let_declaration(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
    ) -> bool {
        let Some(return_value) = self
            .body_statements
            .last()
            .and_then(|it| it.cast::<PsiNode<RsExprStmt>>())
            .map(|statement| statement.syntax_node(db))
            .filter(|statement| statement.semicolon().is_none())
            .and_then(|statement| statement.expr())
        else {
            return false;
        };
        let Some(outer_declaration) = self
            .function_call
            .parent(db)
            .and_then(|parent| parent.cast::<RsLetDecl>())
        else {
            return false;
        };
        let Some(renames) = self.find_renames(db, &outer_declaration, &PsiNode::new(return_value))
        else {
            return false;
        };
        if self.body_statements.len() < 2 {
            return false;
        }
        self.apply_renames(db, &renames, editor);

        let (first, last) = self.body_range(db, self.body_statements.len() - 1);
        replace_with_range(&outer_declaration.syntax(db), &first, &last, editor);
        true
    }

    fn apply_renames(&self, db: &RoverDb, renames: &[Rename], editor: &mut SyntaxEditor) {
        let Some(block) = self.function.block(db) else {
            return;
        };
        let inner_declarations = top_level_declarations(db, &block);
        let scope = AnyRsElement::from(self.function.clone());
        for rename in renames {
            // fn foo() {
            //     let x = 1;
            //     let x = bar(x);  // this is `declaration`, but we want to rename previous `let x` as well
            //     return x;
            // }
            let declaration = &rename.inner_declaration;
            let declarations = RsReferenceElementBase::reference_name(declaration, db)
                .and_then(|name| inner_declarations.get(name.as_str()).cloned())
                .unwrap_or_else(|| vec![declaration.clone()]);
            if !declarations.contains(declaration) {
                tracing::error!(
                    "inlined declaration {declaration:?} is not a top-level declaration"
                );
                continue;
            }
            declarations
                .as_slice()
                .rename_with_usages_to(db, &rename.new_name, &scope, editor);

            if rename.need_mutable {
                make_binding_mutable(db, declaration, &rename.new_name, editor);
            }
        }
    }

    fn find_renames(
        &self,
        db: &RoverDb,
        let_declaration: &PsiNode<RsLetDecl>,
        return_value: &PsiNode<RsExpr>,
    ) -> Option<Vec<Rename>> {
        let block = self.function.block(db)?;
        let pattern = PsiNode::new(let_declaration.syntax_node(db).pat()?);
        let matches = match_pattern_and_expression(db, &pattern, return_value);
        matches
            .into_iter()
            .map(|(outer_pat, return_expr)| {
                // in scope of function call
                let RsPat::PatIdent(outer_declaration) = outer_pat.syntax_node(db) else {
                    return None;
                };
                let outer_binding = outer_declaration.pat_binding()?;
                let new_name = RsReferenceElementBase::reference_name(
                    &PsiNode::new(outer_binding.clone()),
                    db,
                )?;

                // in function body
                let RsExpr::PathExpr(return_path) = return_expr.syntax_node(db) else {
                    return None;
                };
                let return_path = return_path.path().filter(|path| path.path().is_none())?;
                let inner_declaration = PsiNode::new(return_path)
                    .reference(db)?
                    .resolve(db)?
                    .cast::<PsiNode<RsPatBinding>>()?;
                let inner_full_declaration =
                    containing_let_declaration(db, &AnyRsElement::from(inner_declaration.clone()))?;
                if inner_full_declaration.parent(db)?.node_key() != block.node_key() {
                    return None;
                }

                let is_mut = |binding: &RsPatBinding| {
                    binding
                        .binding_mode()
                        .and_then(|mode| mode.mut_())
                        .is_some()
                };
                let need_mutable =
                    is_mut(&outer_binding) && !is_mut(&inner_declaration.syntax_node(db));
                Some(Rename {
                    inner_declaration,
                    new_name: new_name.to_string(),
                    need_mutable,
                })
            })
            .collect()
    }

    fn invoke_generic_case(&self, db: &RoverDb, editor: &mut SyntaxEditor) -> bool {
        let Some(last_statement) = self.body_statements.last() else {
            return false;
        };
        let tail_expr = match last_statement.kind() {
            SyntaxKind::EXPR_STMT => last_statement
                .cast::<PsiNode<RsExprStmt>>()
                .and_then(|statement| statement.syntax_node(db).expr())
                .map(|expr| expr.syntax().clone()),
            SyntaxKind::MACRO_CALL => Some(last_statement.syntax(db)),
            _ => None,
        };
        let statements_count = self.body_statements.len();
        let (return_value, body_statements_count) = match tail_expr {
            Some(tail_expr) => (tail_expr, statements_count - 1),
            None => (
                self.factory.create_expression("()").syntax().clone(),
                statements_count,
            ),
        };
        let function_call = self.function_call.syntax(db);
        self.function_call.replace_with_adding_parentheses(
            db,
            editor,
            &PsiNode::new(RsNode::from(return_value.clone())),
            &self.factory,
        );
        let function_call_replaced =
            unwrap_try_expr_if_possible(db, &function_call, &return_value, editor);

        if body_statements_count == 0 {
            return true;
        }
        let Some(containing_statement) =
            self.find_or_create_containing_statement(&function_call_replaced, editor)
        else {
            return false;
        };
        let (first, last) = self.body_range(db, body_statements_count);
        let mut range = siblings_range(&first, &last);
        range.push(
            self.factory
                .create_whitespace(&statement_separator(&containing_statement))
                .into(),
        );
        editor.insert_all_before(containing_statement, range);
        true
    }

    /// `let _ = || bar(foo());` => `let _ = || { bar(foo()) };`, where `element` is `foo()` and
    /// the result is the new statement `bar(foo())`.
    ///
    /// The result is the node the body statements are inserted before.
    fn find_or_create_containing_statement(
        &self,
        element: &SyntaxNode,
        editor: &mut SyntaxEditor,
    ) -> Option<SyntaxNode> {
        for element in element.ancestors() {
            if element
                .parent()
                .is_some_and(|parent| parent.kind() == SyntaxKind::BLOCK.raw())
            {
                return RsStmt::can_cast(element.kind()).then_some(element);
            }
            if let Some(statement) = self.wrap_in_block_expr_if_possible(&element, editor) {
                return Some(statement);
            }
        }
        tracing::error!("Can't find containing statement");
        None
    }

    fn wrap_in_block_expr_if_possible(
        &self,
        element: &SyntaxNode,
        editor: &mut SyntaxEditor,
    ) -> Option<SyntaxNode> {
        let parent = element.parent()?;
        let expr = if let Some(match_arm) = RsMatchArm::cast(parent.clone()) {
            match_arm.expr()
        } else if let Some(lambda) = RsLambdaExpr::cast(parent.clone()) {
            lambda.expr()
        } else if let Some(constant) = RsConstant::cast(parent.clone()) {
            constant.expr()
        } else {
            return None;
        };
        if expr.as_ref().map(AstNode::syntax) != Some(element) {
            return None;
        }
        if let Some(comma) = RsMatchArm::cast(parent).and_then(|match_arm| match_arm.comma()) {
            editor.delete(comma);
        }
        self.wrap_in_block_expr(element, editor)
    }

    /// Surrounds `element` with the braces of a block expression, `{ \n$text\n }`. The element
    /// becomes the only statement of the block, which is returned.
    fn wrap_in_block_expr(
        &self,
        element: &SyntaxNode,
        editor: &mut SyntaxEditor,
    ) -> Option<SyntaxNode> {
        let block_expr: RsBlockExpr = self.factory.create_block_expr("\n()\n");
        let block: RsBlock = block_expr.block()?;
        let children: Vec<SyntaxElement> = block.syntax().children_with_tokens().collect();
        let statement_index = children
            .iter()
            .position(|child| child.as_node().is_some())?;
        editor.insert_all_before(element.clone(), children[..statement_index].to_vec());
        editor.insert_all_after(element.clone(), children[statement_index + 1..].to_vec());
        Some(element.clone())
    }

    /// The first body statement and the body statement at `end - 1`.
    fn body_range(&self, db: &RoverDb, end: usize) -> (SyntaxNode, SyntaxNode) {
        (
            self.body_statements[0].syntax(db),
            self.body_statements[end - 1].syntax(db),
        )
    }
}

fn match_patterns_and_expressions(
    db: &RoverDb,
    patterns: &[PsiNode<RsPat>],
    expressions: &[PsiNode<RsExpr>],
) -> Vec<(PsiNode<RsPat>, PsiNode<RsExpr>)> {
    patterns
        .iter()
        .zip(expressions)
        .flat_map(|(parameter, argument)| match_pattern_and_expression(db, parameter, argument))
        .collect()
}

fn match_pattern_and_expression(
    db: &RoverDb,
    pattern: &PsiNode<RsPat>,
    expression: &PsiNode<RsExpr>,
) -> Vec<(PsiNode<RsPat>, PsiNode<RsExpr>)> {
    if let (RsPat::PatTup(pattern), RsExpr::TupleExpr(expression)) =
        (pattern.syntax_node(db), expression.syntax_node(db))
    {
        let patterns: Vec<_> = pattern.pat_list().map(PsiNode::new).collect();
        let expressions: Vec<_> = expression.expr_list().map(PsiNode::new).collect();
        if patterns.len() == expressions.len() {
            return match_patterns_and_expressions(db, &patterns, &expressions);
        }
    }
    vec![(pattern.clone(), expression.clone())]
}

fn containing_let_declaration(db: &RoverDb, element: &AnyRsElement) -> Option<PsiNode<RsLetDecl>> {
    let parent = element.parent(db)?;
    if let Some(declaration) = parent.cast::<RsLetDecl>() {
        return Some(declaration);
    }
    if RsPat::can_cast(parent.raw_kind()) {
        return containing_let_declaration(db, &AnyRsElement::from_psi_node(parent)?);
    }
    None
}

fn is_simple_literal(db: &RoverDb, expr: &PsiNode<RsExpr>, single_use: bool) -> bool {
    is_simple_literal_expr(&expr.syntax_node(db), single_use)
}

fn is_simple_literal_expr(expr: &RsExpr, single_use: bool) -> bool {
    match expr {
        RsExpr::UnaryExpr(unary) => unary
            .expr()
            .is_some_and(|expr| is_simple_literal_expr(&expr, single_use)),
        RsExpr::LitExpr(literal) => {
            if single_use {
                return true;
            }
            let Some(kind) = literal.kind() else {
                return false;
            };
            match kind.kind {
                RsLiteralKindKind::Boolean => true,
                RsLiteralKindKind::Integer => kind.integer_value() == Some(0),
                RsLiteralKindKind::String { .. } => kind.raw_value() == Some(""),
                _ => false,
            }
        }
        RsExpr::BinaryExpr(binary) => {
            single_use
                && binary
                    .left()
                    .is_some_and(|left| is_simple_literal_expr(&left, single_use))
                && binary
                    .right()
                    .is_some_and(|right| is_simple_literal_expr(&right, single_use))
        }
        RsExpr::ParenExpr(paren) => {
            single_use
                && paren
                    .expr()
                    .is_some_and(|expr| is_simple_literal_expr(&expr, single_use))
        }
        RsExpr::UnitExpr(_) => true,
        _ => false,
    }
}

/// The bindings of the `let` declarations directly in `block`, grouped by name.
fn top_level_declarations(
    db: &RoverDb,
    block: &PsiNode<RsBlock>,
) -> IndexMap<String, Vec<PsiNode<RsPatBinding>>> {
    let mut declarations: IndexMap<String, Vec<PsiNode<RsPatBinding>>> = IndexMap::new();
    for let_declaration in block.syntax(db).children().filter_map(RsLetDecl::cast) {
        for binding in let_declaration
            .syntax()
            .descendants()
            .skip(1)
            .filter_map(RsPatBinding::cast)
        {
            let binding = PsiNode::new(binding);
            if let Some(name) = RsReferenceElementBase::reference_name(&binding, db) {
                declarations
                    .entry(name.to_string())
                    .or_default()
                    .push(binding);
            }
        }
    }
    declarations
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
        for declaration in self {
            rename_usages(
                db,
                &AnyRsElement::from(declaration.clone()),
                name,
                scope,
                editor,
            );
        }
        for declaration in self {
            declaration.set_name(db, editor, name);
        }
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
        rename_usages(db, &AnyRsElement::from(self.clone()), name, scope, editor);
        self.set_name(db, editor, name);
    }
}

fn rename_usages(
    db: &RoverDb,
    element: &AnyRsElement,
    name: &str,
    scope: &AnyRsElement,
    editor: &mut SyntaxEditor,
) {
    let factory = RsPsiFactory::new();
    for usage in local_references(db, element, &scope.syntax(db)) {
        let Some(name_path) = factory.try_create_path(name, PathParsingMode::Type) else {
            tracing::error!("can't create a path from `{name}`");
            return;
        };
        editor.replace(usage.syntax(db), name_path.syntax().clone());
    }
}

/// Replaces `element` with the siblings from `first` to `last` inclusive.
fn replace_with_range(
    element: &SyntaxNode,
    first: &SyntaxNode,
    last: &SyntaxNode,
    editor: &mut SyntaxEditor,
) {
    editor.replace_with_many(element.clone(), siblings_range(first, last));
}

/// `Some(0)?` -> `0`, where `element` is `Some(0)` that replaces `position`, the operand of the
/// `?`. Returns the position of the result in the edited tree.
fn unwrap_try_expr_if_possible(
    db: &RoverDb,
    position: &SyntaxNode,
    element: &SyntaxNode,
    editor: &mut SyntaxEditor,
) -> SyntaxNode {
    let Some(try_expr) = position.parent().and_then(RsTryExpr::cast) else {
        return position.clone();
    };
    let Some(call) = RsCallExpr::cast(element.clone()) else {
        return position.clone();
    };
    let mut arguments = call
        .value_argument_list()
        .into_iter()
        .flat_map(|list| list.expr_list());
    let (Some(value), None) = (arguments.next(), arguments.next()) else {
        return position.clone();
    };
    let Some(RsExpr::PathExpr(callee)) = call.expr() else {
        return position.clone();
    };
    let Some(variant) = callee
        .path()
        .and_then(|path| PsiNode::new(path).reference(db))
        .and_then(|reference| reference.resolve(db))
        .and_then(|it| it.cast::<PsiNode<RsEnumVariant>>())
    else {
        return position.clone();
    };
    let target = variant.parent_enum(db).node_key();
    let known_items = PsiNode::new(RsNode::from(position.clone())).known_items(db);
    let name = variant.name(db);
    let is_some = name.as_deref() == Some("Some")
        && known_items
            .option(db)
            .is_some_and(|option| option.node_key() == target);
    let is_ok = name.as_deref() == Some("Ok")
        && known_items
            .result(db)
            .is_some_and(|result| result.node_key() == target);
    if is_some || is_ok {
        editor.replace(try_expr.syntax().clone(), value.syntax().clone());
        try_expr.syntax().clone()
    } else {
        position.clone()
    }
}

/// The siblings from `first` to `last` inclusive.
fn siblings_range(first: &SyntaxNode, last: &SyntaxNode) -> Vec<SyntaxElement> {
    let last = SyntaxElement::from(last.clone());
    let mut range = Vec::new();
    for sibling in SyntaxElement::from(first.clone()).siblings_with_tokens(Direction::Next) {
        let is_last = sibling == last;
        range.push(sibling);
        if is_last {
            break;
        }
    }
    range
}

/// The whitespace put between statements inserted before `statement` and the statement: a line
/// break followed by the indent of the statement.
fn statement_separator(statement: &SyntaxNode) -> String {
    let in_block = statement
        .parent()
        .is_some_and(|parent| parent.kind() == SyntaxKind::BLOCK.raw());
    let indent = statement
        .prev_sibling_or_token()
        .and_then(SyntaxElement::into_token)
        .filter(|token| in_block && token.kind() == SyntaxKind::WHITE_SPACE.raw())
        .filter(|token| token.text().contains('\n'))
        .map(|token| text_after_last_newline(token.text()).to_owned())
        .unwrap_or_default();
    format!("\n{indent}")
}

fn text_after_last_newline(text: &str) -> &str {
    text.rsplit('\n').next().unwrap_or(text)
}

/// Makes `binding` mutable, naming it `name`; a parameter of a reference type gets a mutable
/// reference instead.
fn make_binding_mutable(
    db: &RoverDb,
    binding: &PsiNode<RsPatBinding>,
    name: &str,
    editor: &mut SyntaxEditor,
) {
    let factory = RsPsiFactory::new();
    if let Some(parameter) = binding.ancestor_strict::<PsiNode<RsValueParameter>>(db) {
        let parameter_ast = parameter.syntax_node(db);
        let type_ = parameter_ast
            .type_reference()
            .map(|type_| PsiNode::new(type_).skip_parens(db).syntax_node(db));
        if let Some(RsTypeReference::RefLikeType(type_)) = type_ {
            let (Some(type_reference), Some(pat)) = (type_.type_reference(), parameter_ast.pat())
            else {
                return;
            };
            let new_parameter = factory.create_value_parameter(
                &pat.syntax().text(),
                &type_reference,
                true,
                true,
                type_.lifetime().as_ref(),
            );
            editor.replace(
                parameter_ast.syntax().clone(),
                new_parameter.syntax().clone(),
            );
            return;
        }
    }
    let is_ref = binding
        .syntax_node(db)
        .binding_mode()
        .and_then(|mode| mode.ref_())
        .is_some();
    let new_binding = factory.create_pat_binding(name, true, is_ref);
    editor.replace(binding.syntax(db), new_binding.syntax().clone());
}

/// The references to `target` inside `scope`, IntelliJ's
/// `searchReferences(LocalSearchScope(scope))`. Works in trees that aren't files, such as the
/// copies of the inlined function.
fn local_references(db: &RoverDb, target: &AnyRsElement, scope: &SyntaxNode) -> Vec<AnyRsElement> {
    let Some(name) = AnyRsNamedElement::from_psi_node(target.psi()).and_then(|it| it.name(db))
    else {
        return Vec::new();
    };
    scope
        .descendants()
        .filter_map(|node| {
            let reference: Option<Box<dyn RsReference>> = match SyntaxKind::from_raw(node.kind()) {
                Some(SyntaxKind::PATH) => {
                    let path = PsiNode::new(RsPath::cast(node.clone())?);
                    if RsReferenceElementBase::reference_name(&path, db)? != name {
                        return None;
                    }
                    path.reference(db).map(|it| it as Box<dyn RsReference>)
                }
                Some(SyntaxKind::MACRO_BODY_IDENT) => {
                    let ident = PsiNode::new(RsMacroBodyIdent::cast(node.clone())?);
                    if RsReferenceElementBase::reference_name(&ident, db)? != name {
                        return None;
                    }
                    ident.reference(db)
                }
                _ => None,
            };
            reference
                .filter(|reference| reference.is_reference_to(db, target))
                .map(|reference| reference.element())
        })
        .collect()
}

/// The names of the named elements inside `function`.
fn named_descendant_names(db: &RoverDb, function: &PsiNode<RsFunction>) -> FxHashSet<String> {
    function
        .descendants_of_type::<AnyRsNamedElement>(db)
        .iter()
        .filter_map(|element| element.name(db))
        .map(|name| name.to_string())
        .collect()
}

/// The reference of `element` to `function`.
fn reference_of(
    db: &RoverDb,
    element: &AnyRsElement,
    function: &PsiNode<RsFunction>,
) -> Option<Box<dyn RsReference>> {
    match element.kind() {
        SyntaxKind::PATH => element
            .cast::<PsiNode<RsPath>>()?
            .reference(db)
            .map(|it| it as Box<dyn RsReference>),
        SyntaxKind::METHOD_CALL => element.cast::<PsiNode<RsMethodCall>>()?.reference(db),
        _ => function
            .search_references(db, Some(GlobalSearchScope::Project))
            .into_iter()
            .find(|reference| reference.element().node_key() == element.node_key()),
    }
}

fn is_writable(db: &RoverDb, element: &impl PsiElement) -> bool {
    element
        .psi()
        .file_id()
        .is_some_and(|file_id| db.source_root(file_id) != SourceRootKind::MacroExpansion)
}

/// A copy of `function` in a new tree placed into the context of `function`, IntelliJ's
/// `function.copy()` followed by `setContext`.
fn copy_function(db: &RoverDb, function: &PsiNode<RsFunction>) -> PsiNode<RsFunction> {
    let context = function_context(db, function);
    let green = GreenNode::new(
        SyntaxKind::FILE.raw(),
        [function.syntax(db).green().clone().into()],
    );
    let root = SyntaxNode::new_root(green, TreeOrigin::synthetic());
    function_of_copy(db, &root, context.as_ref()).unwrap_or_else(|| function.clone())
}

/// Builds the copy edited by `editor` from `function`, a function copy.
fn finish_copy(
    db: &RoverDb,
    editor: SyntaxEditor,
    function: &PsiNode<RsFunction>,
) -> PsiNode<RsFunction> {
    let context = function_context(db, function);
    match editor.finish() {
        Ok(edit) => function_of_copy(db, &edit.new_root, context.as_ref())
            .unwrap_or_else(|| function.clone()),
        Err(error) => {
            tracing::error!("invalid edit of the inlined function: {error}");
            function.clone()
        }
    }
}

fn function_of_copy(
    db: &RoverDb,
    root: &SyntaxNode,
    context: Option<&AnyRsElement>,
) -> Option<PsiNode<RsFunction>> {
    let function = PsiNode::new(root.children().find_map(RsFunction::cast)?);
    if let Some(context) = context {
        function.set_context(db, context);
    }
    Some(function)
}

/// The context of `function`: its parent, or the context the copy `function` is placed into.
fn function_context(db: &RoverDb, function: &PsiNode<RsFunction>) -> Option<AnyRsElement> {
    let syntax = function.syntax(db);
    if matches!(syntax.origin(), TreeOrigin::Synthetic { .. }) {
        return syntax
            .tree_root()
            .user_data()
            .get(&TREE_CONTEXT)
            .map(|context| (*context).clone());
    }
    function.context(db).and_then(AnyRsElement::from_psi_node)
}

/// Commits `edits` and records them in `applied`.
fn commit_edits(
    db: &RoverDb,
    transaction: &mut PsiTransaction,
    edits: AppliedEdits,
    applied: &mut AppliedEdits,
) -> Result<(), PsiTransactionError> {
    for (file_id, edit) in edits {
        if edit.is_empty() {
            continue;
        }
        transaction.add_file_edit(file_id, edit.clone())?;
        applied.push((file_id, edit));
    }
    if transaction.has_pending_edits() {
        transaction.commit_to_db(db)?;
    }
    Ok(())
}

/// The text changed by the committed edits, reformatted once all usages are inlined, like
/// IntelliJ's postponed formatting of modified PSI. A deletion leaves an empty range at its
/// position.
#[derive(Default)]
struct ChangedRanges {
    ranges: IndexMap<FileId, Vec<TextRange>>,
}

impl ChangedRanges {
    /// Records the text changed by `edit`, moving the ranges recorded before through it.
    fn add(&mut self, file_id: FileId, edit: &TextEdit) {
        let ranges = self.ranges.entry(file_id).or_default();
        ranges.retain_mut(|range| {
            let start = map_offset(edit, range.start(), false);
            let end = map_offset(edit, range.end(), false);
            match start
                .zip(end)
                .and_then(|(start, end)| TextRange::try_new(start, end))
            {
                Some(mapped) => {
                    *range = mapped;
                    true
                }
                None => false,
            }
        });
        let mut shift = 0i64;
        for indel in edit {
            let inserted = i64::from(u32::from(TextSize::of(indel.insert.as_str())));
            let start = i64::from(u32::from(indel.delete.start())) + shift;
            if let (Ok(start), Ok(len)) = (u32::try_from(start), u32::try_from(inserted)) {
                ranges.push(TextRange::at(TextSize::new(start), TextSize::new(len)));
            }
            shift += inserted - i64::from(u32::from(indel.delete.len()));
        }
    }

    fn reformat(
        self,
        db: &RoverDb,
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        for (file_id, ranges) in &self.ranges {
            let Some(root) = db.rust_syntax(*file_id) else {
                continue;
            };
            let edit = reformat_ranges(&root, ranges);
            if edit.is_empty() {
                continue;
            }
            transaction.add_file_edit(*file_id, edit)?;
            transaction.commit_to_db(db)?;
        }
        Ok(())
    }
}

/// Reformats `ranges` of the tree `root`. The line breaks inside the copied code (in a
/// statement, outside of blocks) aren't reformatted: like IntelliJ's reindentation of copied
/// PSI, their lines are shifted along with the first line of the copied element, keeping their
/// indent relative to it.
fn reformat_ranges(root: &SyntaxNode, ranges: &[TextRange]) -> TextEdit {
    if ranges.is_empty() {
        return TextEdit::default();
    }
    let text = root.text();
    let kept: Vec<(SyntaxToken, TextSize)> = root
        .descendants_with_tokens()
        .filter_map(SyntaxElement::into_token)
        .filter(|token| {
            token.kind() == SyntaxKind::WHITE_SPACE.raw() && token.text().contains('\n')
        })
        .filter_map(|token| {
            let range = token.text_range();
            let copy = ranges
                .iter()
                .find(|it| it.start() < range.start() && range.end() < it.end())?;
            let parent = token.parent()?;
            if parent.kind() == SyntaxKind::BLOCK.raw() {
                return None;
            }
            let copied_element = parent
                .ancestors()
                .take_while(|node| copy.contains_range(node.text_range()))
                .take_while(|node| node.kind() != SyntaxKind::BLOCK.raw())
                .last()?;
            Some((token, copied_element.text_range().start()))
        })
        .collect();

    let mut formatted = Vec::new();
    for range in ranges {
        let mut start = range.start();
        for (token, _) in &kept {
            let gap = token.text_range();
            if !range.contains_range(gap) {
                continue;
            }
            if let Some(end) = gap.start().checked_sub(TextSize::new(1))
                && start <= end
            {
                formatted.push(TextRange::new(start, end));
            }
            start = gap.end() + TextSize::new(1);
        }
        if start <= range.end() {
            formatted.push(TextRange::new(start, range.end()));
        }
    }
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(root, &settings);
    let format_edit = format_ranges(&*model, &text, &formatted, settings.common_settings());

    let mut indels: Vec<Indel> = format_edit.iter().cloned().collect();
    for (token, copy_start) in &kept {
        let shift = line_indent_shift(&text, &format_edit, *copy_start);
        if shift == 0 {
            continue;
        }
        let old = token.text();
        let Some((line_feeds, indent)) = old.rsplit_once('\n') else {
            continue;
        };
        let indent = (indent.len() as i64 + shift).max(0) as usize;
        let new_text = format!("{line_feeds}\n{}", " ".repeat(indent));
        indels.push(Indel::replace(token.text_range(), new_text));
    }
    TextEdit::from_indels(indels).unwrap_or(format_edit)
}

/// How much `edit` changes the indent of the line containing `offset` of `text`.
fn line_indent_shift(text: &str, edit: &TextEdit, offset: TextSize) -> i64 {
    let before = &text[..usize::from(offset)];
    let line_start = before.rfind('\n').map_or(0, |index| index + 1);
    let indent = text[line_start..]
        .chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .count();
    let indent_end = TextSize::new((line_start + indent) as u32);
    let line_start = TextSize::new(line_start as u32);
    edit.iter()
        .find(|indel| indel.delete.start() <= line_start && indel.delete.end() == indent_end)
        .and_then(|indel| {
            let (_, new_indent) = indel.insert.rsplit_once('\n')?;
            Some(new_indent.len() as i64 - indent as i64)
        })
        .unwrap_or(0)
}

/// The position of an element in a file, kept up to date across the edits committed while
/// inlining the usages.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TrackedRange {
    file_id: FileId,
    range: TextRange,
    kind: RawSyntaxKind,
}

impl TrackedRange {
    fn of(element: &impl PsiElement) -> Option<TrackedRange> {
        Some(TrackedRange {
            file_id: element.psi().file_id()?,
            range: element.text_range(),
            kind: element.raw_kind(),
        })
    }

    /// The position after `edit` of `file_id`, or `None` if the element is edited away.
    fn map(self, file_id: FileId, edit: &TextEdit) -> Option<TrackedRange> {
        if file_id != self.file_id {
            return Some(self);
        }
        let start = map_offset(edit, self.range.start(), true)?;
        let end = map_offset(edit, self.range.end(), false)?;
        Some(TrackedRange {
            range: TextRange::try_new(start, end)?,
            ..self
        })
    }

    /// The node at the position in the current tree of the file.
    fn locate(&self, db: &RoverDb) -> Option<SyntaxNode> {
        let root = db.rust_syntax(self.file_id)?;
        let token = root.token_at_offset(self.range.start()).right_biased()?;
        token
            .parent_ancestors()
            .take_while(|node| node.text_range().start() == self.range.start())
            .find(|node| node.text_range() == self.range && node.kind() == self.kind)
    }
}

/// Maps `offset` through `edit`. Text inserted exactly at `offset` is placed before a start
/// offset and after an end offset. `None` if the text at the offset is deleted.
fn map_offset(edit: &TextEdit, offset: TextSize, is_start: bool) -> Option<TextSize> {
    let mut result = i64::from(u32::from(offset));
    for indel in edit {
        let (start, end) = (indel.delete.start(), indel.delete.end());
        let is_before = end <= offset && (start < offset || (is_start && start == end));
        if is_before {
            result += i64::from(u32::from(TextSize::of(indel.insert.as_str())))
                - i64::from(u32::from(indel.delete.len()));
            continue;
        }
        if start < offset && offset < end || is_start && start == offset && start < end {
            return None;
        }
        break;
    }
    u32::try_from(result).ok().map(TextSize::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    fn edit(indels: Vec<Indel>) -> TextEdit {
        TextEdit::from_indels(indels).unwrap()
    }

    #[test]
    fn insertion_at_start_shifts_start_but_not_end() {
        let edit = edit(vec![
            Indel::insert(TextSize::new(4), "ab"),
            Indel::insert(TextSize::new(10), "c"),
        ]);
        assert_eq!(
            map_offset(&edit, TextSize::new(4), true),
            Some(TextSize::new(6))
        );
        assert_eq!(
            map_offset(&edit, TextSize::new(10), false),
            Some(TextSize::new(12))
        );
        assert_eq!(
            map_offset(&edit, TextSize::new(10), true),
            Some(TextSize::new(13))
        );
    }

    #[test]
    fn edits_inside_a_range_move_its_end() {
        let edit = edit(vec![Indel::replace(range(6, 9), "1")]);
        assert_eq!(
            map_offset(&edit, TextSize::new(2), true),
            Some(TextSize::new(2))
        );
        assert_eq!(
            map_offset(&edit, TextSize::new(12), false),
            Some(TextSize::new(10))
        );
        assert_eq!(
            map_offset(&edit, TextSize::new(9), false),
            Some(TextSize::new(7))
        );
    }

    #[test]
    fn deleted_offsets_are_lost() {
        let edit = edit(vec![Indel::replace(range(2, 8), "xyz")]);
        assert_eq!(map_offset(&edit, TextSize::new(5), true), None);
        assert_eq!(map_offset(&edit, TextSize::new(5), false), None);
        assert_eq!(map_offset(&edit, TextSize::new(2), true), None);
        assert_eq!(
            map_offset(&edit, TextSize::new(2), false),
            Some(TextSize::new(2))
        );
    }

    #[test]
    fn simple_literals() {
        let factory = RsPsiFactory::new();
        let check = |text: &str, single_use: bool, expected: bool| {
            let expr = factory.create_expression(text);
            assert_eq!(
                is_simple_literal_expr(&expr, single_use),
                expected,
                "{text}"
            );
        };
        check("0", false, true);
        check("1", false, false);
        check("1", true, true);
        check("true", false, true);
        check("\"\"", false, true);
        check("\"a\"", false, false);
        check("-0", false, true);
        check("()", false, true);
        check("1 + 2", false, false);
        check("1 + 2", true, true);
        check("(1)", true, true);
        check("(0)", false, false);
        check("a", true, false);
    }
}
