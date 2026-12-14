//! Lexical scope walking: local bindings, labels, lifetimes and nested scopes.

use super::*;

pub fn process_pat_binding_resolve_variants(
    db: &RoverDb,
    binding: &PsiNode<RsPatBinding>,
    is_completion: bool,
    original_processor: &mut RsResolveProcessor<'_>,
) -> bool {
    if let Some(parent) = binding.parent(db)
        && parent.kind() == SyntaxKind::PAT_FIELD
    {
        let pat_struct = parent
            .parent(db)
            .and_then(|it| it.cast::<nodes::RsPatStruct>())
            .and_then(|it| it.syntax_node(db).path())
            .map(PsiNode::new)
            .and_then(|path| path.reference(db))
            .and_then(|reference| reference.deep_resolve(db))
            .and_then(|it| AnyRsFieldsOwner::from_psi_node(it.psi()));
        if let Some(pat_struct) = pat_struct {
            if process_field_declarations(db, &pat_struct, original_processor) {
                return true;
            }
            if is_completion {
                return false;
            }
        }
    }

    let mut processor = PatBindingFilter {
        db,
        original: original_processor,
        is_completion,
    };
    let ns = if is_completion {
        TYPES_N_VALUES
    } else {
        VALUES
    };
    process_nested_scopes_upwards(db, binding, ns, &mut processor)
}

/// Passes the entries a pattern binding can refer to: constants, and in completion also the
/// paths that can start a pattern.
struct PatBindingFilter<'a, 'p> {
    db: &'a RoverDb,
    original: &'a mut RsResolveProcessor<'p>,
    is_completion: bool,
}

impl RsResolveProcessorBase<AnyScopeEntry> for PatBindingFilter<'_, '_> {
    fn process(&mut self, entry: AnyScopeEntry) -> bool {
        if !self.original.accepts_name(entry.name()) {
            return false;
        }
        let element = entry.element();
        let is_constant = element.is_constant_like(self.db);
        let is_path_or_destructable = matches!(
            element.kind(),
            SyntaxKind::FILE
                | SyntaxKind::MOD_ITEM
                | SyntaxKind::ENUM_ITEM
                | SyntaxKind::ENUM_VARIANT
                | SyntaxKind::STRUCT_ITEM
        );
        if !(is_constant || (self.is_completion && is_path_or_destructable)) {
            return false;
        }
        self.original.process(entry)
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.original.names()
    }
}

pub fn process_label_resolve_variants(
    db: &RoverDb,
    label: &PsiNode<RsLabel>,
    processor: &mut RsResolveProcessor<'_>,
    process_beyond_label_barriers: bool,
) -> bool {
    let mut prev_scope = FxHashMap::default();
    for scope in label.contexts(db) {
        if !process_beyond_label_barriers && is_label_barrier(db, &scope) {
            return false;
        }
        let Some(labeled_expression) = AnyRsLabeledExpression::from_psi_node(scope) else {
            continue;
        };
        let Some(label_decl) = labeled_expression.label_decl(db) else {
            continue;
        };
        let stop =
            process_with_shadowing_and_update_scope(&mut prev_scope, LIFETIMES, processor, |it| {
                it.process_named_element(db, &label_decl.into(), LIFETIMES)
            });
        if stop {
            return true;
        }
    }
    false
}

/// Whether labels can't be referenced across `scope`: closures, functions, constants, and
/// async or const blocks.
fn is_label_barrier(db: &RoverDb, scope: &PsiNode<RsNode>) -> bool {
    match scope.kind() {
        SyntaxKind::LAMBDA_EXPR | SyntaxKind::FUNCTION | SyntaxKind::CONSTANT => true,
        SyntaxKind::BLOCK_EXPR => scope
            .cast::<nodes::RsBlockExpr>()
            .is_some_and(|it| it.is_async(db) || it.is_const(db)),
        _ => false,
    }
}

pub fn resolve_label_reference(
    db: &RoverDb,
    element: &PsiNode<RsLabel>,
    process_beyond_label_barriers: bool,
) -> Vec<AnyRsElement> {
    collect_resolve_variants(db, element.reference_name(db).as_deref(), |it| {
        process_label_resolve_variants(db, element, it, process_beyond_label_barriers)
    })
}

pub fn process_lifetime_resolve_variants(
    db: &RoverDb,
    lifetime: &PsiNode<RsLifetime>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    if lifetime.is_predefined(db) {
        return false;
    }
    for scope in lifetime.contexts(db) {
        let lifetime_parameters =
            if let Some(decl) = AnyRsGenericDeclaration::from_psi_node(scope.clone()) {
                decl.lifetime_parameters(db)
            } else if let Some(where_clause) = scope.cast::<nodes::RsWhereClause>() {
                where_clause
                    .where_pred_list(db)
                    .into_iter()
                    .filter_map(|it| it.for_lifetimes(db))
                    .flat_map(|it| it.lifetime_parameter_list(db))
                    .collect()
            } else if let Some(for_in_type) = scope.cast::<nodes::RsForInType>() {
                for_in_type
                    .for_lifetimes(db)
                    .map(|it| it.lifetime_parameter_list(db))
                    .unwrap_or_default()
            } else if let Some(polybound) = scope.cast::<nodes::RsPolybound>() {
                polybound
                    .for_lifetimes(db)
                    .map(|it| it.lifetime_parameter_list(db))
                    .unwrap_or_default()
            } else {
                continue;
            };
        let lifetime_parameters = lifetime_parameters
            .into_iter()
            .map(AnyRsNamedElement::from)
            .collect::<Vec<_>>();
        if processor.process_all(db, &lifetime_parameters, LIFETIMES) {
            return true;
        }
    }
    false
}

/// Calls `original_processor` on the local variables visible at `place`.
pub fn process_local_variables(
    db: &RoverDb,
    place: &impl RsElement,
    mut original_processor: impl FnMut(PsiNode<RsPatBinding>),
) {
    let mut processor = create_processor(|v| {
        if let Some(binding) = v.element().cast::<PsiNode<RsPatBinding>>() {
            original_processor(binding);
        }
    });
    let start = place.psi();
    let hygiene_filter = make_hygiene_filter(db, &start);
    walk_up(
        db,
        &start,
        |it| AnyRsItemElement::can_cast(it.raw_kind()),
        true,
        |came_from, scope| {
            process_lexical_declarations(
                db,
                scope,
                came_from,
                VALUES,
                &*hygiene_filter,
                ItemProcessingMode::WithPrivateImports,
                false,
                &mut processor,
            )
        },
    );
}

/// Processes the declarations of `scope` visible from its child `came_from`.
#[allow(clippy::too_many_arguments)]
fn process_lexical_declarations(
    db: &RoverDb,
    scope: &AnyRsElement,
    came_from: &PsiNode<RsNode>,
    ns: Namespaces,
    hygiene_filter: &dyn Fn(&PsiNode<RsPatBinding>) -> bool,
    ipm: ItemProcessingMode,
    locals_hidden: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let is_came_from = |node: &PsiNode<RsNode>| node.node_key() == came_from.node_key();
    let process_generic_parameters =
        |decl: &AnyRsGenericDeclaration, processor: &mut RsResolveProcessor<'_>| {
            if ns.contains(TYPES) {
                let type_parameters = decl
                    .type_parameters(db)
                    .into_iter()
                    .map(AnyRsNamedElement::from)
                    .collect::<Vec<_>>();
                if processor.process_all(db, &type_parameters, TYPES) {
                    return true;
                }
            }
            if ns.contains(VALUES) {
                let const_parameters = decl
                    .const_parameters(db)
                    .into_iter()
                    .map(AnyRsNamedElement::from)
                    .collect::<Vec<_>>();
                if processor.process_all(db, &const_parameters, VALUES) {
                    return true;
                }
            }
            false
        };

    match scope.kind() {
        SyntaxKind::FILE | SyntaxKind::MOD_ITEM => {
            if let Some(mod_) = scope.cast::<AnyRsMod>()
                && process_item_declarations(db, &AnyRsItemsOwner::from(mod_), ns, processor, ipm)
            {
                return true;
            }
        }

        SyntaxKind::TYPE_ALIAS => {
            if let Some(decl) = scope.cast::<AnyRsGenericDeclaration>()
                && process_generic_parameters(&decl, processor)
            {
                return true;
            }
        }

        SyntaxKind::STRUCT_ITEM
        | SyntaxKind::ENUM_ITEM
        | SyntaxKind::TRAIT_ITEM
        | SyntaxKind::IMPL_ITEM => {
            let Some(decl) = scope.cast::<AnyRsGenericDeclaration>() else {
                return false;
            };
            if process_generic_parameters(&decl, processor) {
                return true;
            }
            if processor.process_simple("Self", TYPES_N_VALUES, scope.clone()) {
                return true;
            }
            if let Some(impl_) = scope.cast::<PsiNode<nodes::RsImplItem>>()
                && let Some(trait_ref) = impl_.trait_ref(db)
            {
                // Really should be unnamed, but "_" is not a valid name in Rust.
                if processor.lazy("_", TYPES, || {
                    trait_ref.resolve_to_trait(db).map(Into::into)
                }) {
                    return true;
                }
            }
        }

        SyntaxKind::FUNCTION => {
            let Some(function) = scope.cast::<PsiNode<RsFunction>>() else {
                return false;
            };
            if let Some(decl) = scope.cast::<AnyRsGenericDeclaration>()
                && process_generic_parameters(&decl, processor)
            {
                return true;
            }
            // `came_from` being a block prevents switches to AST in cases like
            // `fn foo(a: usize, b: [u8; SIZE])`. Note that rustc really processes them and
            // shows E0435 on `fn foo(a: usize, b: [u8; a])`.
            if ns.contains(VALUES) && !locals_hidden && came_from.kind() == SyntaxKind::BLOCK {
                if let Some(self_param) = function.self_parameter(db)
                    && processor.process_simple("self", VALUES, self_param)
                {
                    return true;
                }
                for parameter in function.value_parameters(db) {
                    let Some(pat) = parameter.syntax_node(db).pat() else {
                        continue;
                    };
                    if process_pattern(
                        db,
                        &PsiNode::new(pat),
                        came_from,
                        ns,
                        hygiene_filter,
                        processor,
                    ) {
                        return true;
                    }
                }
            }
        }

        SyntaxKind::BLOCK | SyntaxKind::REPL_CODE_FRAGMENT_ELEMENT => {
            // All non strictly preceding let declarations are filtered out:
            //
            // ```
            // let x = 92; // visible
            // let x = x;  // not visible
            //         ^ context.place
            // let x = 62; // not visible
            // ```
            let block = scope.cast::<PsiNode<nodes::RsBlock>>();
            let mut prev_scope = FxHashMap::default();
            if ns.contains(VALUES) && !locals_hidden {
                let stmts: Vec<PsiNode<RsNode>> = match &block {
                    Some(block) => block
                        .expanded_stmts_and_tail_expr(db)
                        .0
                        .iter()
                        .map(PsiNode::upcast)
                        .collect(),
                    None => RsCodeFragment::from_root(&scope.syntax(db))
                        .map(|fragment| fragment.stmt_list().iter().map(|it| it.psi()).collect())
                        .unwrap_or_default(),
                };
                let mut let_decls = Vec::new();
                for stmt in stmts {
                    if is_came_from(&stmt) {
                        break;
                    }
                    if let Some(let_decl) = stmt.cast::<nodes::RsLetDecl>() {
                        let_decls.push(let_decl);
                    }
                }

                let mut shadowing_processor = processor
                    .wrap_with_shadowing_processor_and_immediately_update_scope(
                        &mut prev_scope,
                        VALUES,
                    );
                for let_decl in let_decls.iter().rev() {
                    let Some(pat) = let_decl.syntax_node(db).pat() else {
                        continue;
                    };
                    if process_pattern(
                        db,
                        &PsiNode::new(pat),
                        came_from,
                        ns,
                        hygiene_filter,
                        &mut shadowing_processor,
                    ) {
                        return true;
                    }
                }
            }

            let Some(items_owner) = scope.cast::<AnyRsItemsOwner>() else {
                return false;
            };
            return process_with_shadowing(&prev_scope, ns, processor, |it| {
                process_item_declarations(
                    db,
                    &items_owner,
                    ns,
                    it,
                    ItemProcessingMode::WithPrivateImports,
                )
            });
        }

        SyntaxKind::FOR_EXPR => {
            let Some(for_expr) = scope.cast::<PsiNode<nodes::RsForExpr>>() else {
                return false;
            };
            let for_expr = for_expr.syntax_node(db);
            if for_expr
                .expr()
                .is_some_and(|it| is_came_from(&PsiNode::new(it).upcast()))
            {
                return false;
            }
            if !ns.contains(VALUES) {
                return false;
            }
            if let Some(pat) = for_expr.pat()
                && process_pattern(
                    db,
                    &PsiNode::new(pat),
                    came_from,
                    ns,
                    hygiene_filter,
                    processor,
                )
            {
                return true;
            }
        }

        SyntaxKind::IF_EXPR => {
            let Some(if_expr) = scope.cast::<PsiNode<nodes::RsIfExpr>>() else {
                return false;
            };
            let if_expr = if_expr.syntax_node(db);
            if !if_expr
                .block()
                .is_some_and(|it| is_came_from(&PsiNode::new(it).upcast()))
            {
                return false;
            }
            let expr = if_expr
                .condition()
                .and_then(|it| it.expr())
                .map(PsiNode::new);
            return process_let_exprs(
                db,
                expr.as_ref(),
                came_from,
                ns,
                hygiene_filter,
                processor,
                &mut FxHashMap::default(),
            );
        }

        SyntaxKind::WHILE_EXPR => {
            let Some(while_expr) = scope.cast::<PsiNode<nodes::RsWhileExpr>>() else {
                return false;
            };
            let while_expr = while_expr.syntax_node(db);
            if !while_expr
                .block()
                .is_some_and(|it| is_came_from(&PsiNode::new(it).upcast()))
            {
                return false;
            }
            let expr = while_expr
                .condition()
                .and_then(|it| it.expr())
                .map(PsiNode::new);
            return process_let_exprs(
                db,
                expr.as_ref(),
                came_from,
                ns,
                hygiene_filter,
                processor,
                &mut FxHashMap::default(),
            );
        }

        SyntaxKind::BINARY_EXPR => {
            let Some(binary_expr) = scope.cast::<PsiNode<nodes::RsBinaryExpr>>() else {
                return false;
            };
            if !binary_expr
                .right(db)
                .is_some_and(|it| is_came_from(&it.upcast()))
            {
                return false;
            }
            return process_let_exprs(
                db,
                binary_expr.left(db).as_ref(),
                came_from,
                ns,
                hygiene_filter,
                processor,
                &mut FxHashMap::default(),
            );
        }

        SyntaxKind::LAMBDA_EXPR => {
            if !ns.contains(VALUES) {
                return false;
            }
            let Some(lambda) = scope.cast::<PsiNode<nodes::RsLambdaExpr>>() else {
                return false;
            };
            if !lambda
                .syntax_node(db)
                .expr()
                .is_some_and(|it| is_came_from(&PsiNode::new(it).upcast()))
            {
                return false;
            }
            for parameter in lambda.value_parameters(db) {
                if let Some(pat) = parameter.syntax_node(db).pat()
                    && process_pattern(
                        db,
                        &PsiNode::new(pat),
                        came_from,
                        ns,
                        hygiene_filter,
                        processor,
                    )
                {
                    return true;
                }
            }
        }

        SyntaxKind::MATCH_ARM => {
            let Some(match_arm) = scope.cast::<PsiNode<nodes::RsMatchArm>>() else {
                return false;
            };
            let match_arm = match_arm.syntax_node(db);
            let Some(pat) = match_arm.pat().map(PsiNode::new) else {
                return false;
            };
            let guard_expr = match_arm
                .match_arm_guard()
                .and_then(|it| it.expr())
                .map(PsiNode::new);
            let expr_is_came_from = match_arm
                .expr()
                .is_some_and(|it| is_came_from(&PsiNode::new(it).upcast()));
            let Some(guard_expr) = guard_expr.filter(|_| expr_is_came_from) else {
                return process_pattern(db, &pat, came_from, ns, hygiene_filter, processor);
            };
            let mut prev_scope = FxHashMap::default();
            if process_let_exprs(
                db,
                Some(&guard_expr),
                came_from,
                ns,
                hygiene_filter,
                processor,
                &mut prev_scope,
            ) {
                return true;
            }
            return process_with_shadowing(&prev_scope, ns, processor, |it| {
                process_pattern(db, &pat, came_from, ns, hygiene_filter, it)
            });
        }

        _ => {}
    }
    false
}

/// Processes the bindings of `pattern`. Several bindings of a single (or-)pattern may have
/// the same name, but they all must bind the same variables, so only the first one is
/// processed.
fn process_pattern(
    db: &RoverDb,
    pattern: &PsiNode<RsPat>,
    came_from: &PsiNode<RsNode>,
    ns: Namespaces,
    hygiene_filter: &dyn Fn(&PsiNode<RsPatBinding>) -> bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    if !ns.contains(VALUES) {
        return false;
    }
    if came_from.node_key() == pattern.node_key() {
        return false;
    }

    // See https://github.com/rust-lang/rfcs/blob/master/text/2535-or-patterns.md
    let mut already_processed_names = FxHashSet::default();
    let mut pattern_processor = processor.wrap_with_filter(|e: &AnyScopeEntry| {
        already_processed_names.insert(SmolStr::new(e.name()))
    });

    !process_elements_with_macros(db, pattern, |node: &PsiNode<RsNode>| {
        if let Some(field) = node.cast::<nodes::RsPatField>()
            && !field.exists_after_expansion_self(db)
        {
            return TreeStatus::SkipChildren;
        }
        let Some(binding) = node.cast::<RsPatBinding>() else {
            return TreeStatus::VisitChildren;
        };
        let Some(name) = binding.name(db) else {
            return TreeStatus::SkipChildren;
        };
        let result = pattern_processor.lazy(&name, VALUES, || {
            let in_pat_field = binding
                .parent(db)
                .is_some_and(|it| it.kind() == SyntaxKind::PAT_FIELD);
            let visible =
                (in_pat_field || !binding.is_reference_to_constant(db)) && hygiene_filter(&binding);
            visible.then(|| binding.clone().into())
        });
        if result {
            TreeStatus::Abort
        } else {
            TreeStatus::SkipChildren
        }
    })
}

/// Processes the bindings of the `let` expressions of a condition chain.
fn process_let_exprs(
    db: &RoverDb,
    expr: Option<&PsiNode<RsExpr>>,
    came_from: &PsiNode<RsNode>,
    ns: Namespaces,
    hygiene_filter: &dyn Fn(&PsiNode<RsPatBinding>) -> bool,
    processor: &mut RsResolveProcessor<'_>,
    prev_scope: &mut FxHashMap<SmolStr, Namespaces>,
) -> bool {
    fn process(
        db: &RoverDb,
        expr: &PsiNode<RsExpr>,
        came_from: &PsiNode<RsNode>,
        ns: Namespaces,
        hygiene_filter: &dyn Fn(&PsiNode<RsPatBinding>) -> bool,
        processor: &mut RsResolveProcessor<'_>,
    ) -> bool {
        if expr.node_key() == came_from.node_key() {
            return false;
        }
        if let Some(let_expr) = expr.cast::<nodes::RsLetExpr>() {
            let Some(pat) = let_expr.syntax_node(db).pat() else {
                return false;
            };
            return process_pattern(
                db,
                &PsiNode::new(pat),
                came_from,
                ns,
                hygiene_filter,
                processor,
            );
        }
        if let Some(binary_expr) = expr.cast::<nodes::RsBinaryExpr>() {
            if let Some(right) = binary_expr.right(db)
                && process(db, &right, came_from, ns, hygiene_filter, processor)
            {
                return true;
            }
            let Some(left) = binary_expr.left(db) else {
                return false;
            };
            return process(db, &left, came_from, ns, hygiene_filter, processor);
        }
        false
    }

    let Some(expr) = expr else {
        return false;
    };
    if expr.node_key() == came_from.node_key() {
        return false;
    }
    let mut shadowing_processor =
        processor.wrap_with_shadowing_processor_and_immediately_update_scope(prev_scope, VALUES);
    process(
        db,
        expr,
        came_from,
        ns,
        hygiene_filter,
        &mut shadowing_processor,
    )
}

pub fn process_nested_scopes_upwards(
    db: &RoverDb,
    scope_start: &impl RsElement,
    ns: Namespaces,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    process_nested_scopes_upwards_with_ctx(db, scope_start, ns, None, processor)
}

/// Processes the declarations of the scopes enclosing `scope_start` up to the containing
/// module, then the items of the module and of the prelude. `ctx` provides the already
/// computed mod info of the containing module.
pub fn process_nested_scopes_upwards_with_ctx(
    db: &RoverDb,
    scope_start: &impl RsElement,
    ns: Namespaces,
    ctx: Option<&PathResolutionContext<'_>>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let start = scope_start.psi();
    let hygiene_filter: HygieneFilter<'_> = if start.kind() == SyntaxKind::PATH && ns == VALUES {
        make_hygiene_filter(db, &start)
    } else {
        Box::new(|_| true)
    };
    let mut prev_scope = FxHashMap::default();
    // Declarations of types cannot refer to local variables and function parameters of the
    // enclosing blocks, so there is no need to switch to the AST to look for them.
    let mut locals_hidden = false;
    walk_up(
        db,
        &start,
        |it| AnyRsMod::can_cast(it.raw_kind()),
        true,
        |came_from, scope| {
            let Some(scope_mod) = scope.cast::<AnyRsMod>() else {
                let stop =
                    process_with_shadowing_and_update_scope(&mut prev_scope, ns, processor, |it| {
                        process_lexical_declarations(
                            db,
                            scope,
                            came_from,
                            ns,
                            &*hygiene_filter,
                            ItemProcessingMode::WithPrivateImports,
                            locals_hidden,
                            it,
                        )
                    });
                locals_hidden |= is_type_declaration_header(scope, came_from);
                return stop;
            };

            // `RsModInfo` already stored in `ctx` is reused.
            let mod_info = match ctx {
                Some(ctx) => ctx.get_containing_mod_info(&scope_mod).cloned(),
                None => get_mod_info(db, &AnyRsItemsOwner::from(scope_mod)),
            };
            let Some(mod_info) = mod_info else {
                return false;
            };

            let stop =
                process_with_shadowing_and_update_scope(&mut prev_scope, ns, processor, |it| {
                    process_item_declarations_using_mod_info(
                        db,
                        true,
                        &mod_info,
                        ns,
                        it,
                        ItemProcessingMode::WithPrivateImportsNExternCrates,
                    )
                });
            if stop {
                return true;
            }

            if let Some(prelude_mod_info) = find_prelude_using_mod_info(db, &mod_info) {
                return process_with_shadowing(&prev_scope, ns, processor, |it| {
                    process_item_declarations_using_mod_info(
                        db,
                        true,
                        &prelude_mod_info,
                        ns,
                        it,
                        ItemProcessingMode::WithoutPrivateImports,
                    )
                });
            }

            false
        },
    )
}

type HygieneFilter<'a> = Box<dyn Fn(&PsiNode<RsPatBinding>) -> bool + 'a>;

/// The main part of the [hygiene](https://rustc-dev-guide.rust-lang.org/macro-expansion.html#hygiene)
/// implementation: a binding is visible from `anchor` only if both come from the same macro
/// expansion (or both don't come from macros).
fn make_hygiene_filter<'a>(db: &'a RoverDb, anchor: &PsiNode<RsNode>) -> HygieneFilter<'a> {
    let anchor_file = if !anchor.is_expanded_from_macro(db) {
        // This branch prevents AST access.
        anchor.containing_file(db)
    } else {
        match anchor.find_macro_call_from_which_leaf_is_expanded(db) {
            Some(call) => call.containing_file(db),
            None => anchor.containing_file(db),
        }
    };
    let anchor_hygienic_scope = anchor_file.map(|it| unwrap_code_fragments(db, &it));

    Box::new(move |binding| {
        let Some(name_identifier) = binding.name_identifier(db) else {
            return false;
        };
        let binding_file = match name_identifier.find_macro_call_from_which_leaf_is_expanded(db) {
            Some(call) => call.containing_file(db),
            None => binding.containing_file(db),
        };
        let binding_hygienic_scope = binding_file.map(|it| unwrap_code_fragments(db, &it));
        anchor_hygienic_scope == binding_hygienic_scope
    })
}

fn unwrap_code_fragments(db: &RoverDb, file: &RsFileBase) -> RsFileBase {
    let mut file = file.clone();
    while let RsFileBase::CodeFragment(fragment) = &file {
        match fragment.context().containing_file(db) {
            Some(context_file) => file = context_file,
            None => break,
        }
    }
    file
}
