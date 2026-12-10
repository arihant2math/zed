//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceParameter/impl.kt

use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::presentation::TypeRenderingExt;
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode};
use rover_core::psi::ext::{
    AnyRsAbstractable, RsAbstractableExt, RsAbstractableOwner, RsElementExt, RsFunctionExt,
    RsNameIdentifierOwner, RsNamedElement,
};
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_db::GlobalSearchScope;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsExpr, RsFunction, RsImplItem, RsMethodCall, RsPatBinding, RsPath,
    RsTypeReference, RsValueArgumentList, RsValueParameter, RsValueParameterList,
};
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::FxBuildHasher;
use smol_str::SmolStr;

use super::ui::show_enclosing_functions_chooser;
use crate::framework::editor::{InlineTemplate, RangeMarker, TemplateExpression, TemplateSegment};
use crate::framework::refactoring::RefactoringContext;
use crate::refactoring::{
    ExtraxtExpressionUtilsExt, RsNameSuggestionsRsExprExt, find_occurrences_with_parent,
    move_editor_to_name_element, show_error_message_for_extract_parameter,
    show_occurrences_chooser,
};

const NEW_PARAMETER_VARIABLE: &str = "PARAMETER";
const NEW_PARAMETER_USAGE_VARIABLE: &str = "PARAMETER_USAGE";

pub fn extract_expression(ctx: &mut RefactoringContext<'_>, expr: &PsiNode<RsExpr>) {
    let enclosing_functions = find_enclosing_functions(ctx, expr);
    match enclosing_functions.as_slice() {
        [] => {
            let message = RsBundle::message(
                "dialog.message.no.suitable.function.to.extract.parameter.found",
                &[],
            );
            show_error_message_for_extract_parameter(ctx.editor, &message);
        }
        [function] => replace_expression_occurrences(ctx, expr, function),
        _ => {
            if let Some(chosen_function) =
                show_enclosing_functions_chooser(ctx, &enclosing_functions)
            {
                replace_expression_occurrences(ctx, expr, &chosen_function);
            }
        }
    }
}

fn replace_expression_occurrences(
    ctx: &mut RefactoringContext<'_>,
    expr: &PsiNode<RsExpr>,
    function: &PsiNode<RsFunction>,
) {
    let occurrences = find_occurrences_with_parent(ctx.db, function, expr);
    let Some(occurrences_to_replace) =
        show_occurrences_chooser(ctx.db, &*ctx.editor, &mut *ctx.ui, expr, &occurrences)
    else {
        return;
    };
    replace_expression(ctx, function, &occurrences_to_replace);
}

fn replace_expression(
    ctx: &mut RefactoringContext<'_>,
    function: &PsiNode<RsFunction>,
    exprs: &[PsiNode<RsExpr>],
) {
    if exprs.is_empty() {
        return;
    }
    let owner = function.owner(ctx.db);
    let replace_for_trait = matches!(owner, RsAbstractableOwner::Trait(_)) || owner.is_trait_impl();
    ParamIntroducer::new(ctx).replace_expressions(function, exprs, replace_for_trait);
}

fn find_enclosing_functions(
    ctx: &RefactoringContext<'_>,
    expr: &PsiNode<RsExpr>,
) -> Vec<PsiNode<RsFunction>> {
    expr.ancestors_of_type::<PsiNode<RsFunction>>(ctx.db)
        .collect()
}

/// The editors of the trees changed by the refactoring, one for each tree.
#[derive(Default)]
struct SyntaxEditors {
    editors: IndexMap<SyntaxNode, SyntaxEditor, FxBuildHasher>,
}

impl SyntaxEditors {
    fn for_node(&mut self, node: &SyntaxNode) -> &mut SyntaxEditor {
        let root = node.root();
        self.editors
            .entry(root.clone())
            .or_insert_with(|| SyntaxEditor::new(root))
    }
}

struct ParamIntroducer<'a, 'db> {
    ctx: &'a mut RefactoringContext<'db>,
    psi_factory: RsPsiFactory,
}

impl<'a, 'db> ParamIntroducer<'a, 'db> {
    fn new(ctx: &'a mut RefactoringContext<'db>) -> ParamIntroducer<'a, 'db> {
        ParamIntroducer {
            ctx,
            psi_factory: RsPsiFactory::new(),
        }
    }

    /// Introduces a new parameter to the chosen function and replaces chosen expression
    /// occurrences with a newly introduced param.
    ///
    /// * `function`: function to append a new param
    /// * `exprs`: expressions to be replaced with a new param
    /// * `replace_for_trait`: if true then the new param will be introduced for all trait
    ///   function implementations
    fn replace_expressions(
        &mut self,
        function: &PsiNode<RsFunction>,
        exprs: &[PsiNode<RsExpr>],
        replace_for_trait: bool,
    ) {
        let db = self.ctx.db;
        let Some(expr) = exprs.first() else {
            return;
        };
        let Some(type_ref) = self
            .psi_factory
            .try_create_type(&expr.type_(db).render_insertion_safe_default(db))
        else {
            return;
        };

        let suggested_names = expr.suggested_names(db);

        let trait_function = match function.super_item(db) {
            Some(AnyRsAbstractable::Function(super_function)) => super_function,
            _ => function.clone(),
        };
        let function_usages = if replace_for_trait {
            self.find_function_usages_with_impl(&trait_function)
        } else {
            self.find_function_usages(function)
        };

        let mut editors = SyntaxEditors::default();
        self.append_new_argument(&mut editors, &function_usages, expr);
        if replace_for_trait {
            for trait_or_impl_function in self.get_trait_and_impls(&trait_function) {
                if trait_or_impl_function != *function {
                    self.introduce_param(
                        &mut editors,
                        &trait_or_impl_function,
                        &suggested_names.default,
                        &type_ref,
                    );
                }
            }
        }
        self.introduce_param(&mut editors, function, &suggested_names.default, &type_ref);
        let name = self.psi_factory.create_expression(&suggested_names.default);
        for expr in exprs {
            let old = expr.syntax(db);
            editors.for_node(&old).replace(old, name.syntax().clone());
        }

        let Some(function_name) = function.name_identifier(db) else {
            return;
        };
        let Some(file_edit) = self.add_edits(editors) else {
            return;
        };
        let function_offset = function_name.text_range().start();
        if let Err(error) = self.ctx.commit() {
            tracing::error!("cannot introduce a parameter: {error}");
            return;
        }

        let Some(new_param) = file_edit
            .apply_to_offset(function_offset)
            .and_then(|offset| self.find_new_param(offset))
        else {
            return;
        };
        let new_binding = move_editor_to_name_element(db, &mut *self.ctx.editor, Some(&new_param));
        if let Some(new_binding) = new_binding {
            self.perform_inplace_rename(&new_binding);
        }
    }

    /// Adds the edits of `editors` to the transaction. Returns the edit of the file of the
    /// editor, `None` if some edit is invalid.
    fn add_edits(&mut self, editors: SyntaxEditors) -> Option<TextEdit> {
        let editor_file_id = self.ctx.editor.file_id();
        let mut file_edits = Vec::with_capacity(editors.editors.len());
        for (root, editor) in editors.editors {
            let Some(file_id) = root.file_id() else {
                tracing::error!("cannot introduce a parameter: the edited tree has no file");
                return None;
            };
            match editor.finish() {
                Ok(edit) => file_edits.push((file_id, edit.text_edit)),
                Err(error) => {
                    tracing::error!("cannot introduce a parameter: {error}");
                    return None;
                }
            }
        }
        let mut editor_file_edit = None;
        for (file_id, edit) in file_edits {
            if file_id == editor_file_id {
                editor_file_edit = Some(edit.clone());
            }
            if let Err(error) = self.ctx.transaction.add_file_edit(file_id, edit) {
                tracing::error!("cannot introduce a parameter: {error}");
                return None;
            }
        }
        editor_file_edit
    }

    /// The parameter added to the function whose name starts at `name_offset` in the edited
    /// file.
    fn find_new_param(
        &self,
        name_offset: rover_base::text::TextSize,
    ) -> Option<PsiNode<RsValueParameter>> {
        let db = self.ctx.db;
        let file = RsFile::from_file_id(db, self.ctx.editor.file_id())?;
        let root = file.syntax_node(db);
        let token = root.syntax().token_at_offset(name_offset).right_biased()?;
        let function = token
            .parent_ancestors()
            .find_map(RsFunction::cast)
            .map(PsiNode::new)?;
        function.raw_value_parameters(db).pop()
    }

    /// Lets the user rename the new parameter together with its usages.
    fn perform_inplace_rename(&mut self, binding: &PsiNode<RsPatBinding>) {
        let db = self.ctx.db;
        let file_id = self.ctx.editor.file_id();
        let Some(identifier) = binding.syntax_node(db).identifier() else {
            return;
        };
        let range = identifier.text_range();
        let mut usage_ranges: Vec<TextRange> = binding
            .search_references(db, None)
            .iter()
            .filter_map(|reference| {
                let element = reference.element();
                if element.psi().file_id() != Some(file_id) {
                    return None;
                }
                let range_in_element = reference.range_in_element(db);
                let start = element.text_range().start();
                Some(TextRange::new(
                    start + range_in_element.start(),
                    start + range_in_element.end(),
                ))
            })
            .filter(|usage_range| *usage_range != range)
            .collect();
        usage_ranges.sort_by_key(|usage_range| usage_range.start());
        usage_ranges.dedup();

        let mut segments = vec![TemplateSegment {
            range,
            variable: SmolStr::new_static(NEW_PARAMETER_VARIABLE),
            expression: TemplateExpression::Original,
            always_stop_at: true,
        }];
        segments.extend(usage_ranges.into_iter().map(|usage_range| TemplateSegment {
            range: usage_range,
            variable: SmolStr::new_static(NEW_PARAMETER_USAGE_VARIABLE),
            expression: TemplateExpression::Variable(SmolStr::new_static(NEW_PARAMETER_VARIABLE)),
            always_stop_at: false,
        }));
        let template = InlineTemplate { range, segments };
        let editor = &mut *self.ctx.editor;
        let selection = editor.selection_range();
        let caret = editor.add_range_marker(
            RangeMarker::new(TextRange::empty(editor.caret_offset())).greedy(true, true),
        );
        let result = editor.run_template(template, Vec::new());
        if let Some(caret_range) = editor.marker_range(caret) {
            editor.move_caret_to_offset(caret_range.end());
        }
        editor.dispose_range_marker(caret);
        match selection {
            Some(selection) => editor.set_selection(selection.start(), selection.end()),
            None => editor.remove_selection(),
        }
        if let Err(error) = result {
            tracing::error!("cannot rename the introduced parameter: {error}");
        }
    }

    fn append_new_argument(
        &self,
        editors: &mut SyntaxEditors,
        usages: &[AnyRsElement],
        value: &PsiNode<RsExpr>,
    ) {
        let db = self.ctx.db;
        for usage in usages {
            let argument_list = if let Some(path) = usage.cast::<PsiNode<RsPath>>() {
                let Some(call) = path.ancestor_or_self::<PsiNode<RsCallExpr>>(db) else {
                    return;
                };
                call.syntax_node(db).value_argument_list()
            } else if let Some(method_call) = usage.cast::<PsiNode<RsMethodCall>>() {
                method_call.syntax_node(db).value_argument_list()
            } else {
                continue;
            };
            if let Some(argument_list) = argument_list {
                self.introduce_value_argument(editors, value, &PsiNode::new(argument_list));
            }
        }
    }

    fn find_function_usages(&self, chosen_function: &PsiNode<RsFunction>) -> Vec<AnyRsElement> {
        chosen_function
            .search_references(self.ctx.db, Some(GlobalSearchScope::Project))
            .iter()
            .map(|reference| reference.element())
            .collect()
    }

    fn get_trait_and_impls(
        &self,
        trait_function: &PsiNode<RsFunction>,
    ) -> Vec<PsiNode<RsFunction>> {
        let db = self.ctx.db;
        let RsAbstractableOwner::Trait(trait_) = trait_function.owner(db) else {
            return Vec::new();
        };
        let mut functions: Vec<_> = trait_
            .search_references(db, Some(GlobalSearchScope::Project))
            .iter()
            .filter_map(|reference| {
                self.find_descendant_function(reference.as_ref(), trait_function)
            })
            .collect();
        functions.push(trait_function.clone());
        functions
    }

    fn find_function_usages_with_impl(
        &self,
        trait_function: &PsiNode<RsFunction>,
    ) -> Vec<AnyRsElement> {
        self.get_trait_and_impls(trait_function)
            .iter()
            .flat_map(|function| self.find_function_usages(function))
            .collect()
    }

    fn find_descendant_function(
        &self,
        trait_impl_ref: &dyn RsReference,
        function_to_search: &PsiNode<RsFunction>,
    ) -> Option<PsiNode<RsFunction>> {
        let db = self.ctx.db;
        let trait_impl = trait_impl_ref
            .element()
            .parent(db)?
            .parent(db)?
            .cast::<RsImplItem>()?;
        let name = function_to_search.name(db);
        trait_impl
            .descendants_of_type::<PsiNode<RsFunction>>(db)
            .into_iter()
            .find(|function| function.name(db) == name)
    }

    fn create_param(&self, name: &str, type_ref: &RsTypeReference) -> RsValueParameter {
        self.create_param_list(name, type_ref)
            .value_parameter_list()
            .next()
            .expect("invariant: the created parameter list has a parameter")
    }

    fn create_param_list(&self, name: &str, type_ref: &RsTypeReference) -> RsValueParameterList {
        self.psi_factory
            .create_simple_value_parameter_list(name, type_ref)
    }

    fn introduce_value_argument(
        &self,
        editors: &mut SyntaxEditors,
        value: &PsiNode<RsExpr>,
        argument_list: &PsiNode<RsValueArgumentList>,
    ) {
        let db = self.ctx.db;
        let argument_list = argument_list.syntax_node(db);
        let editor = editors.for_node(argument_list.syntax());
        let value = value.syntax(db);
        match argument_list.expr_list().last() {
            None => {
                if let Some(lparen) = argument_list.lparen() {
                    editor.insert_after(lparen, value);
                }
            }
            Some(last) => {
                editor.insert_all_after(
                    last.syntax().clone(),
                    vec![
                        self.psi_factory.create_comma().into(),
                        self.psi_factory.create_whitespace(" ").into(),
                        value.into(),
                    ],
                );
            }
        }
    }

    fn introduce_param(
        &self,
        editors: &mut SyntaxEditors,
        func: &PsiNode<RsFunction>,
        name: &str,
        type_ref: &RsTypeReference,
    ) {
        let db = self.ctx.db;
        let params = func.raw_value_parameters(db);
        let Some(parent) = func.syntax_node(db).value_parameter_list() else {
            return;
        };
        let new_param = self.create_param(name, type_ref);
        let editor = editors.for_node(parent.syntax());
        let preceding_parameter = match params.last() {
            Some(last) => Some(last.syntax(db)),
            None => parent
                .self_parameter()
                .map(|self_parameter| self_parameter.syntax().clone()),
        };
        match preceding_parameter {
            Some(anchor) => editor.insert_all_after(
                anchor,
                vec![
                    self.psi_factory.create_comma().into(),
                    self.psi_factory.create_whitespace(" ").into(),
                    new_param.syntax().clone().into(),
                ],
            ),
            None => {
                if let Some(first) = parent.syntax().first_child_or_token() {
                    editor.insert_after(first, new_param.syntax().clone());
                }
            }
        }
    }
}
