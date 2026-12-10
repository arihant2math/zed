//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/extractFunction/RsExtractFunctionHandler.kt

use std::sync::Arc;

use rover_base::text::{TextRange, TextSize};
use rover_core::import::ImportCandidate;
use rover_core::import::rs_import_helper::RsImportHelper;
use rover_core::presentation::{PsiRenderingOptions, RsPsiRenderer, RsPsiRendererExt};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    RsAbstractableExt, RsAbstractableOwner, RsBlockExt, RsElementExt, RsFunctionExt, RsImplItemExt,
    RsNamedElement, RsStmtRsExprStmtExt,
};
use rover_core::psi::rs_file::RsFileBase;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::rs_cached_impl_item::RsCachedImplItem;
use rover_core::types::ty::TyKind;
use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsBreakExpr, RsExpr, RsExprStmt, RsFunction, RsImplItem, RsMembers, RsPat,
    RsPatBinding, RsRetExpr, RsStmt, RsTryExpr,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use super::rs_extract_function_config::{
    ControlFlowElements, ReturnKind, RsExtractFunctionConfig, find_control_flow_elements,
};
use super::ui::extract_function_dialog;
use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::editor::Editor;
use crate::framework::refactoring::{RefactoringContext, RefactoringHandler};
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::refactoring::rs_rename_processor::{RenameTarget, RsRenameProcessor, UsageInfo};
use crate::surround_with::utils::UtilsExt;
use crate::utils::extract_utils::GenericConstraints;
use crate::utils::import::import_candidates;

/// Extracts the selected statements or expression into a new function.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExtractFunctionHandler;

impl RefactoringHandler for RsExtractFunctionHandler {
    fn is_available_on_element_in_editor_and_file(
        &self,
        _db: &RoverDb,
        _element: &SyntaxToken,
        _editor: &Editor,
        _file: &RsFileBase,
    ) -> bool {
        true
    }

    fn invoke(&self, ctx: &mut RefactoringContext<'_>) {
        if ctx.file.as_file().is_none() {
            return;
        }
        let (start, end) = match ctx.editor.selection_range() {
            Some(range) => (range.start(), range.end()),
            None => {
                let caret = ctx.editor.caret_offset();
                (caret, caret)
            }
        };
        let db = ctx.db;
        let Some(mut config) = RsExtractFunctionConfig::create(db, &ctx.file, start, end) else {
            return;
        };
        if !extract_function_dialog(db, &mut config, &mut *ctx.ui) {
            return;
        }
        self.extract_function(ctx, &config);
    }
}

impl RsExtractFunctionHandler {
    fn extract_function(&self, ctx: &mut RefactoringContext<'_>, config: &RsExtractFunctionConfig) {
        let db = ctx.db;
        let factory = RsPsiFactory::new();
        let root = config.function.syntax(db).root();
        let Some(file_id) = root.file_id() else {
            return;
        };

        let mut editor = SyntaxEditor::new(root);
        let Some(extracted) = self.add_extracted_function(db, config, &factory, &mut editor) else {
            return;
        };
        self.replace_old_statements_with_call_expr(db, config, &factory, &mut editor);
        let edit = match editor.finish() {
            Ok(edit) => edit.text_edit,
            Err(error) => {
                tracing::error!("invalid extract function edit: {error}");
                return;
            }
        };
        let Some(mut function_offset) = inserted_text_offset(&edit, &extracted.syntax().text())
        else {
            tracing::error!("the extracted function is missing in the edit");
            return;
        };
        let changed_ranges = inserted_ranges(&edit);
        if ctx.transaction.add_file_edit(file_id, edit).is_err() || ctx.commit().is_err() {
            return;
        }

        let reformat = reformat_ranges(db, file_id, &changed_ranges);
        if !reformat.is_empty() {
            function_offset = reformat
                .apply_to_offset(function_offset)
                .unwrap_or(function_offset);
            if ctx.transaction.add_file_edit(file_id, reformat).is_err() || ctx.commit().is_err() {
                return;
            }
        }

        let Some(function) = function_at(db, file_id, function_offset) else {
            return;
        };
        let new_names: Vec<String> = config
            .value_parameters()
            .filter(|it| it.is_selected)
            .map(|it| it.name.clone())
            .collect();
        self.rename_function_parameters(ctx, &function, &new_names);

        let Some(function) = function_at(db, file_id, function_offset) else {
            return;
        };
        let mut candidates = Vec::new();
        RsImportHelper::import_type_references_from_tys(
            db,
            &function,
            &config.parameters_and_return_types(),
            true,
            true,
            &mut |candidate: &ImportCandidate| candidates.push(candidate.clone()),
        );
        let mut import_editor = SyntaxEditor::new(function.syntax(db).root());
        import_candidates(db, &mut import_editor, &candidates, &function);
        if ctx.transaction.add_syntax_edit(import_editor).is_err() {
            return;
        }
        if ctx.commit().is_err() {
            tracing::warn!("failed to import the types of the extracted function");
        }
    }

    /// Inserts the extracted function after the function it is extracted from, or into an
    /// inherent impl of the type if that function is a trait impl member. Returns the inserted
    /// function.
    fn add_extracted_function(
        &self,
        db: &RoverDb,
        config: &RsExtractFunctionConfig,
        factory: &RsPsiFactory,
        editor: &mut SyntaxEditor,
    ) -> Option<RsFunction> {
        let function = factory.create_function(&config.function_text(db));
        let function = self.adjust_control_flow(db, config, function);
        match config.function.owner(db) {
            RsAbstractableOwner::Impl {
                impl_,
                is_inherent: false,
            } => {
                let (members, rbrace) = match self.find_existing_inherent_impl(db, &impl_) {
                    Some(existing) => {
                        let members = existing.members(db)?.syntax_node(db);
                        let rbrace = members.rbrace();
                        (members, rbrace)
                    }
                    None => {
                        let members = self
                            .create_new_inherent_impl(db, &impl_, factory, editor)?
                            .members()?;
                        let rbrace = members.rbrace();
                        (members, rbrace)
                    }
                };
                let new = vec![
                    factory.create_whitespace("\n\n").into(),
                    function.syntax().clone().into(),
                ];
                insert_before_rbrace(editor, &members, rbrace, new);
            }
            _ => {
                let function_node = config.function.syntax_node(db);
                function_block(&function_node)?.rbrace()?;
                editor.insert_all_after(
                    function_node.syntax().clone(),
                    vec![
                        factory.create_whitespace("\n\n").into(),
                        function.syntax().clone().into(),
                    ],
                );
            }
        }
        Some(function)
    }

    /// Rewrites the control flow expressions of the freshly created `function` that leave the
    /// extracted code so that the function reports them according to the return kind.
    fn adjust_control_flow(
        &self,
        db: &RoverDb,
        config: &RsExtractFunctionConfig,
        function: RsFunction,
    ) -> RsFunction {
        let factory = RsPsiFactory::new();
        let Some(block) = function_block(&function) else {
            return function;
        };
        let Some(ControlFlowElements {
            control_flow_elements,
            ..
        }) = find_control_flow_elements(db, &[PsiNode::new(block).upcast()])
        else {
            return function;
        };

        let replace_returns =
            |function: RsFunction, get_value: &dyn Fn(Option<String>) -> String| {
                edit_function(&function, |editor| {
                    self.replace_each_with_return(
                        db,
                        &control_flow_elements,
                        &factory,
                        editor,
                        get_value,
                    );
                })
            };
        let append_statement = |function: RsFunction, text: &str| {
            edit_function(&function, |editor| {
                let Some(block) = function_block(&function).map(PsiNode::new) else {
                    return;
                };
                if let Some(tail) = block.syntax_tail_stmt(db) {
                    tail.add_semicolon_if_needed(db, editor);
                }
                block.add_statement(
                    db,
                    editor,
                    factory.create_statement(text).syntax().clone().into(),
                );
            })
        };
        let wrap_tail = |function: RsFunction, constructor: &str| {
            edit_function(&function, |editor| {
                let tail = function_block(&function)
                    .and_then(|block| PsiNode::new(block).syntax_tail_stmt(db));
                if let Some(tail) = tail {
                    self.wrap_with(db, &tail, constructor, &factory, editor);
                }
            })
        };

        match config.return_kind {
            ReturnKind::Value => function,
            ReturnKind::Bool => {
                let function = replace_returns(function, &|_| "true".to_owned());
                append_statement(function, "false")
            }
            ReturnKind::OptionControlFlow => {
                let function = replace_returns(function, &|it| {
                    format!("Some({})", it.as_deref().unwrap_or("()"))
                });
                append_statement(function, "None")
            }
            ReturnKind::OptionValue => {
                let function = replace_returns(function, &|_| "None".to_owned());
                wrap_tail(function, "Some")
            }
            ReturnKind::Result => {
                let function = replace_returns(function, &|it| {
                    format!("Err({})", it.as_deref().unwrap_or("()"))
                });
                wrap_tail(function, "Ok")
            }
            ReturnKind::TryOperator => {
                let Some(constructor) = config
                    .control_flow
                    .as_ref()
                    .and_then(|it| it.try_operator_info.as_ref())
                    .map(|it| it.success_variant.as_str())
                else {
                    return function;
                };
                let tail = function_block(&function)
                    .and_then(|block| PsiNode::new(block).syntax_tail_stmt(db));
                let tail_try_expr = tail
                    .as_ref()
                    .and_then(|tail| tail.syntax_node(db).expr())
                    .and_then(|expr| RsTryExpr::cast(expr.syntax().clone()));
                if let Some(try_expr) = tail_try_expr {
                    edit_function(&function, |editor| {
                        if let Some(inner) = try_expr.expr() {
                            editor.replace(try_expr.syntax().clone(), inner.syntax().clone());
                        }
                    })
                } else if matches!(config.output_variables.type_.kind(), TyKind::Unit(_)) {
                    append_statement(function, &format!("{constructor}(())"))
                } else {
                    wrap_tail(function, constructor)
                }
            }
        }
    }

    fn replace_each_with_return(
        &self,
        db: &RoverDb,
        elements: &[PsiNode<RsNode>],
        factory: &RsPsiFactory,
        editor: &mut SyntaxEditor,
        get_value: impl Fn(Option<String>) -> String,
    ) {
        for element in elements {
            if element.cast::<RsTryExpr>().is_some() {
                continue;
            }
            let old_value = self
                .get_control_flow_value(db, element)
                .map(|value| value.text(db));
            let new_value = get_value(old_value);
            let new_expr = factory.create_expression(&format!("return {new_value}"));
            editor.replace(element.syntax(db), new_expr.syntax().clone());
        }
    }

    fn get_control_flow_value(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
    ) -> Option<PsiNode<RsExpr>> {
        let expr = if let Some(ret) = element.cast::<RsRetExpr>() {
            ret.syntax_node(db).expr()
        } else if let Some(break_) = element.cast::<RsBreakExpr>() {
            break_.syntax_node(db).expr()
        } else {
            None
        };
        expr.map(PsiNode::new)
    }

    fn wrap_with(
        &self,
        db: &RoverDb,
        stmt: &PsiNode<RsExprStmt>,
        constructor: &str,
        factory: &RsPsiFactory,
        editor: &mut SyntaxEditor,
    ) {
        let stmt = stmt.syntax_node(db);
        let new_expr =
            factory.create_expression(&format!("{constructor}({})", stmt.syntax().text()));
        if let Some(expr) = stmt.expr() {
            editor.replace(expr.syntax().clone(), new_expr.syntax().clone());
        }
    }

    /// Finds the inherent impl corresponding to `trait_impl` among the impls at the same tree
    /// level (e.g. top-level impls if `trait_impl` is a top-level impl).
    fn find_existing_inherent_impl(
        &self,
        db: &RoverDb,
        trait_impl: &PsiNode<RsImplItem>,
    ) -> Option<PsiNode<RsImplItem>> {
        debug_assert!(trait_impl.trait_ref(db).is_some());
        let cached_trait_impl = RsCachedImplItem::for_impl(db, trait_impl);
        let trait_impl_type = cached_trait_impl.type_and_generics(db);
        let parent = trait_impl.syntax(db).parent()?;
        parent
            .children()
            .filter_map(RsImplItem::cast)
            .map(PsiNode::new)
            .find(|impl_| {
                let cached_impl = RsCachedImplItem::for_impl(db, impl_);
                let Some((_, generics, const_generics)) = cached_impl.type_and_generics(db) else {
                    return false;
                };
                cached_impl.is_inherent()
                    && cached_impl.is_valid
                    && !cached_impl.is_negative_impl
                    && generics.is_empty()
                    && const_generics.is_empty()
                    && cached_impl.type_and_generics(db) == trait_impl_type
            })
    }

    /// Inserts an empty inherent impl for the type of `trait_impl` right after it and returns
    /// the inserted impl.
    fn create_new_inherent_impl(
        &self,
        db: &RoverDb,
        trait_impl: &PsiNode<RsImplItem>,
        factory: &RsPsiFactory,
        editor: &mut SyntaxEditor,
    ) -> Option<RsImplItem> {
        let type_reference = trait_impl.type_reference(db)?;
        let constraints = GenericConstraints::create(db, trait_impl)
            .filter_by_type_references(db, std::slice::from_ref(&type_reference));

        let renderer = RsPsiRenderer::new(PsiRenderingOptions::default());
        let type_parameters = constraints.build_type_parameters(db);
        let type_text = renderer.render_type_reference(db, &type_reference);
        let where_clause = constraints.build_where_clause(db);

        let text = format!("impl{type_parameters} {type_text} {where_clause}{{}}");
        let new_impl = factory.try_create_impl_item(&text)?;
        editor.insert_all_after(
            trait_impl.syntax(db),
            vec![
                factory.create_whitespace("\n\n").into(),
                new_impl.syntax().clone().into(),
            ],
        );
        Some(new_impl)
    }

    /// The extracted function is inserted with the original parameter names; renames them to
    /// the names chosen by the user.
    fn rename_function_parameters(
        &self,
        ctx: &mut RefactoringContext<'_>,
        function: &PsiNode<RsFunction>,
        new_names: &[String],
    ) {
        let db = ctx.db;
        let (Some(file_id), start) = (function.file_id(), function.text_range().start()) else {
            return;
        };
        for (index, new_name) in new_names.iter().enumerate() {
            let Some(function) = function_at(db, file_id, start) else {
                return;
            };
            let Some(parameter) = parameter_bindings(db, &function).into_iter().nth(index) else {
                return;
            };
            if parameter.name(db).as_deref() == Some(new_name.as_str()) {
                continue;
            }
            let Some(target) = AnyRsElement::from_psi_node(parameter.upcast()) else {
                continue;
            };
            let function_range = function.text_range();
            let usages: Vec<UsageInfo> = parameter
                .search_references(db, None)
                .into_iter()
                .filter(|reference| {
                    let element = reference.element();
                    element.tree_id() == function.tree_id()
                        && function_range.contains_range(element.text_range())
                })
                .map(|reference| UsageInfo::from_reference(db, Arc::from(reference)))
                .collect();
            let renamed = RsRenameProcessor.rename_element(
                db,
                &mut ctx.transaction,
                &RenameTarget::Element(target),
                new_name,
                &usages,
            );
            if renamed.is_err() || ctx.commit().is_err() {
                tracing::warn!("failed to rename a parameter of the extracted function");
                return;
            }
        }
    }

    fn replace_old_statements_with_call_expr(
        &self,
        db: &RoverDb,
        config: &RsExtractFunctionConfig,
        factory: &RsPsiFactory,
        editor: &mut SyntaxEditor,
    ) {
        let call = self.generate_function_call_full(db, config);
        let Some((last, rest)) = config.elements.split_last() else {
            return;
        };
        delete_with_whitespace(editor, rest);
        let SyntaxElement::Node(last) = last.clone() else {
            return;
        };
        if RsExpr::can_cast(last.kind()) {
            let call = call.strip_suffix(';').unwrap_or(&call);
            editor.replace(last, factory.create_expression(call).syntax().clone());
        } else if RsStmt::can_cast(last.kind()) {
            editor.replace(last, factory.create_statement(&call).syntax().clone());
        }
    }

    fn generate_function_call_full(
        &self,
        db: &RoverDb,
        config: &RsExtractFunctionConfig,
    ) -> String {
        let call = self.generate_function_call(db, config);
        let let_prefix = config
            .output_variables
            .expr_text
            .as_ref()
            .map(|it| format!("let {it} = "))
            .unwrap_or_default();
        let is_unit = matches!(config.output_variables.type_.kind(), TyKind::Unit(_));
        let need_semicolon = !let_prefix.is_empty()
            || (is_unit
                && (config.control_flow.is_none()
                    || config.return_kind == ReturnKind::TryOperator));
        let control_flow = config
            .control_flow
            .as_ref()
            .map(|it| it.text.as_str())
            .unwrap_or("null");
        let mut text = match config.return_kind {
            ReturnKind::Value => format!("{let_prefix}{call}"),
            ReturnKind::Bool => format!("if {call} {{ {control_flow}; }}"),
            ReturnKind::OptionControlFlow => {
                format!("if let Some(value) = {call} {{\n{control_flow} value;\n}}")
            }
            ReturnKind::OptionValue => {
                format!(
                    "{let_prefix}match {call} {{\nSome(value) => value,\nNone => {control_flow},\n}}"
                )
            }
            ReturnKind::Result => format!(
                "{let_prefix}match {call} {{\nOk(value) => value,\nErr(value) => {control_flow} value,\n}}"
            ),
            ReturnKind::TryOperator => format!("{let_prefix}{call}?"),
        };
        if need_semicolon {
            text.push(';');
        }
        text
    }

    fn generate_function_call(&self, db: &RoverDb, config: &RsExtractFunctionConfig) -> String {
        let self_ = if config.parameters.first().is_some_and(|it| it.is_self()) {
            "self."
        } else if config.function.owner(db).is_impl_or_trait() {
            "Self::"
        } else {
            ""
        };
        let await_ = if config.is_async { ".await" } else { "" };
        format!(
            "{self_}{}({}){await_}",
            config.name,
            config.arguments_text()
        )
    }
}

/// Deletes the consecutive siblings `elements` like successive `PsiElement.delete` calls do:
/// whenever a deletion brings two whitespaces together, the one with fewer line breaks goes,
/// the right one on a tie.
fn delete_with_whitespace(editor: &mut SyntaxEditor, elements: &[SyntaxElement]) {
    let is_whitespace = |token: &SyntaxToken| token.kind() == SyntaxKind::WHITE_SPACE.raw();
    let line_breaks = |token: &SyntaxToken| token.text().matches('\n').count();
    let mut left = elements
        .first()
        .and_then(SyntaxElement::prev_token)
        .filter(is_whitespace);
    for element in elements {
        editor.delete(element.clone());
        let right = element.next_token().filter(is_whitespace);
        left = match (left, right) {
            (Some(left), Some(right)) if line_breaks(&left) < line_breaks(&right) => {
                editor.delete(left);
                Some(right)
            }
            (Some(left), Some(right)) => {
                editor.delete(right);
                Some(left)
            }
            (left, None) => left,
            (None, right) => right,
        };
    }
}

fn function_block(function: &RsFunction) -> Option<RsBlock> {
    support::child(function.syntax())
}

/// Applies `edit` to the tree of `function` and returns the edited function.
fn edit_function(function: &RsFunction, edit: impl FnOnce(&mut SyntaxEditor)) -> RsFunction {
    let mut editor = SyntaxEditor::new(function.syntax().clone());
    edit(&mut editor);
    match editor.finish() {
        Ok(edit) => edit
            .new_root
            .descendants()
            .find_map(RsFunction::cast)
            .unwrap_or_else(|| function.clone()),
        Err(error) => {
            tracing::error!("invalid extract function edit: {error}");
            function.clone()
        }
    }
}

fn insert_before_rbrace(
    editor: &mut SyntaxEditor,
    members: &RsMembers,
    rbrace: Option<SyntaxToken>,
    new: Vec<SyntaxElement>,
) {
    match rbrace {
        Some(rbrace) => editor.insert_all_before(rbrace, new),
        None => {
            for element in new {
                editor.append_child(members.syntax(), element);
            }
        }
    }
}

/// The offset in the edited text of the first occurrence of `text` in the inserted texts.
fn inserted_text_offset(edit: &TextEdit, text: &str) -> Option<TextSize> {
    let mut delta = 0i64;
    for indel in edit.iter() {
        let start = i64::from(u32::from(indel.delete.start())) + delta;
        if let Some(position) = indel.insert.find(text) {
            return u32::try_from(start + position as i64)
                .ok()
                .map(TextSize::new);
        }
        delta += indel.insert.len() as i64 - i64::from(u32::from(indel.delete.len()));
    }
    None
}

/// The ranges of the edited text that `edit` changed.
fn inserted_ranges(edit: &TextEdit) -> Vec<TextRange> {
    let mut delta = 0i64;
    let mut ranges = Vec::new();
    for indel in edit.iter() {
        let start = i64::from(u32::from(indel.delete.start())) + delta;
        let len = indel.insert.len() as i64;
        if let Ok(start) = u32::try_from(start) {
            ranges.push(TextRange::at(
                TextSize::new(start),
                TextSize::new(len as u32),
            ));
        }
        delta += len - i64::from(u32::from(indel.delete.len()));
    }
    ranges
}

/// The edit reformatting `ranges` of the current text of `file_id`.
fn reformat_ranges(
    db: &RoverDb,
    file_id: rover_base::ids::FileId,
    ranges: &[TextRange],
) -> TextEdit {
    let (Some(root), Some(text)) = (db.rust_syntax(file_id), db.file_text(file_id)) else {
        return TextEdit::default();
    };
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    format_ranges(&*model, &text, ranges, settings.common_settings())
}

/// The function of the current tree of `file_id` that starts at `offset`.
fn function_at(
    db: &RoverDb,
    file_id: rover_base::ids::FileId,
    offset: TextSize,
) -> Option<PsiNode<RsFunction>> {
    let root = db.rust_syntax(file_id)?;
    let token = root.token_at_offset(offset).right_biased()?;
    token
        .parent_ancestors()
        .find(|node| RsFunction::can_cast(node.kind()) && node.text_range().start() == offset)
        .and_then(RsFunction::cast)
        .map(PsiNode::new)
}

/// The bindings of the parameters of `function` that are plain identifiers.
fn parameter_bindings(db: &RoverDb, function: &PsiNode<RsFunction>) -> Vec<PsiNode<RsPatBinding>> {
    function
        .raw_value_parameters(db)
        .iter()
        .filter_map(|parameter| match parameter.syntax_node(db).pat()? {
            RsPat::PatIdent(ident) => ident.pat_binding().map(PsiNode::new),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use rover_syntax::text_edit::Indel;

    use super::*;

    fn range(start: u32, end: u32) -> TextRange {
        TextRange::new(TextSize::new(start), TextSize::new(end))
    }

    fn edit() -> TextEdit {
        TextEdit::from_indels(vec![
            Indel::replace(range(2, 5), "x"),
            Indel::insert(TextSize::new(10), "\n\nfn f() {}"),
        ])
        .unwrap()
    }

    #[test]
    fn finds_inserted_function_in_edited_text() {
        assert_eq!(
            inserted_text_offset(&edit(), "fn f() {}"),
            Some(TextSize::new(10))
        );
        assert_eq!(inserted_text_offset(&edit(), "fn g() {}"), None);
    }

    #[test]
    fn computes_changed_ranges_in_edited_text() {
        assert_eq!(inserted_ranges(&edit()), vec![range(2, 3), range(8, 19)]);
    }
}
