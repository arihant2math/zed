//! Resolution of macro calls, derives and exported macros.

use super::*;

const EXPORTED_MACROS: CacheNs = CacheNs::new("EXPORTED_KEY");
const VISIBLE_MACROS: CacheNs = CacheNs::new("VISIBLE_MACROS");

pub fn process_macro_reference_variants(
    db: &RoverDb,
    ref_: &PsiNode<RsMacroReference>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let Some(definition) = ref_.ancestor_strict::<PsiNode<nodes::RsMacroCase>>(db) else {
        return false;
    };
    let Some(macro_pattern) = definition.syntax_node(db).macro_pattern() else {
        return false;
    };
    let simple =
        PsiNode::new(macro_pattern).descendants_of_type::<PsiNode<nodes::RsMacroBinding>>(db);
    simple
        .into_iter()
        .any(|it| processor.process_named_element(db, &it.into(), TYPES))
}

pub fn process_proc_macro_resolve_variants(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    original_processor: &mut RsResolveProcessor<'_>,
    is_completion: bool,
) -> bool {
    let qualifier = path.qualifier(db);
    let mut processor = original_processor.wrap_with_filter(|it: &AnyScopeEntry| {
        !AnyRsMacroDefinitionBase::can_cast(it.element().raw_kind())
    });
    if qualifier.is_none() {
        process_macro_call_variants_in_scope(db, path, true, &mut processor)
    } else {
        process_macro_call_path_resolve_variants(db, path, is_completion, &mut processor)
    }
}

pub fn process_derive_trait_resolve_variants(
    db: &RoverDb,
    element: &PsiNode<RsPath>,
    trait_name: &str,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    process_nested_scopes_upwards(db, element, MACROS, processor);
    // FIXME: support custom items with the same name as known derivable traits (i.e.
    //  `foo::bar::Clone`)
    let known_derive = KNOWN_DERIVABLE_TRAITS
        .get(trait_name)
        .and_then(|it| it.find_trait(db, &element.known_items(db)));
    match known_derive {
        Some(known_derive) => processor.process_named_element(db, &known_derive.into(), TYPES),
        None => {
            let traits =
                RsNamedElementIndex::find_elements_by_name(db, trait_name, &GlobalSearchScope::All)
                    .into_iter()
                    .filter(|it| matches!(it, AnyRsNamedElement::TraitItem(_)))
                    .collect::<Vec<_>>();
            processor.process_all(db, &traits, TYPES)
        }
    }
}

pub fn process_macro_call_path_resolve_variants(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    is_completion: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let Some(qualifier) = path.qualifier(db) else {
        if path.has_colon_colon(db) && path.is_at_least_edition_2018(db) {
            return false;
        }
        if is_completion {
            return process_macro_call_variants_in_scope(db, path, false, processor);
        }
        if !path.came_from_macro_call(db) {
            // Handles `#[macro_export(local_inner_macros)]`. This "recursive" macro resolve
            // is not a problem: the macro the path is expanded from is resolved, so it can't
            // run into infinite recursion, and macros are expanded step by step, so the
            // result of that resolution should be cached already.
            let expanded_from = path
                .find_macro_call_expanded_from_non_recursive(db)
                .and_then(|it| it.psi().cast::<RsMacroCall>());
            if let Some(result) = expanded_from
                .and_then(|it| it.resolve_to_macro_and_process_local_inner_macros(db, processor))
            {
                return result;
            }
        }
        let reference_name = path.reference_name(db);
        let resolved = pick_first_resolve_entry(db, reference_name.as_deref(), |it| {
            process_macro_call_variants_in_scope(db, path, false, it)
        });
        return resolved.is_some_and(|it| processor.process(it));
    };

    let call = path
        .parent(db)
        .and_then(AnyRsPossibleMacroCall::from_psi_node)
        .filter(|it| it.can_be_macro_call(db));
    match call {
        Some(call) => {
            if is_completion {
                // `MACRO_DOLLAR_CRATE_IDENTIFIER` doesn't need handling here.
                process_qualified_path_resolve_variants(
                    db,
                    None,
                    true,
                    MACROS,
                    &qualifier,
                    path,
                    Some(&call.psi()),
                    processor,
                )
            } else {
                let Some(def) = call.resolve_to_macro_using_new_resolve(db) else {
                    return false;
                };
                let single_name = processor
                    .names()
                    .filter(|names| names.len() == 1)
                    .and_then(|names| names.iter().next().cloned());
                let Some(name) = single_name.or_else(|| def.name(db)) else {
                    return false;
                };
                processor.process_simple(&name, MACROS, def)
            }
        }
        None => {
            // Only 1 or 2-segment paths are allowed: `foo!()` or `foo::bar!()`, but not
            // `foo::bar::baz!();`.
            if qualifier.path(db).is_some() {
                return false;
            }
            process_macros_exported_by_crate_path(db, &path.clone().into(), &qualifier, processor)
        }
    }
}

fn process_macros_exported_by_crate_path(
    db: &RoverDb,
    context: &AnyRsElement,
    crate_name: &PsiNode<RsPath>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let Some(crate_root) = find_dependency_crate_by_name_path(db, context, crate_name) else {
        return false;
    };
    process_macros_exported_by_crate(db, &crate_root, processor)
}

fn process_macros_exported_by_crate(
    db: &RoverDb,
    crate_root: &RsFile,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let exported_macros = exported_macros_as_scope_entries(db, crate_root);
    process_all_scope_entries(&exported_macros, processor)
}

pub fn process_macro_call_variants_in_scope(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    ignore_legacy_macros: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let MacroResolveResult {
        result,
        used_new_resolve,
    } = MacroResolver::process_macros_in_lexical_order_upward_from(
        db,
        path,
        ignore_legacy_macros,
        &mut *processor,
    );
    if result || used_new_resolve {
        return result;
    }

    let Some(AnyRsMod::File(crate_root)) = path.crate_root(db) else {
        return false;
    };
    let Some(prelude) = implicit_stdlib_crate(db, &RsFile::new(crate_root)) else {
        return false;
    };
    process_all_scope_entries(
        &exported_macros_as_scope_entries(db, &prelude.crate_root),
        processor,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MacroResolveResult {
    result: bool,
    used_new_resolve: bool,
}

impl MacroResolveResult {
    const TRUE: MacroResolveResult = MacroResolveResult::new(true, false);
    const FALSE: MacroResolveResult = MacroResolveResult::new(false, false);

    pub(super) const fn new(result: bool, used_new_resolve: bool) -> MacroResolveResult {
        MacroResolveResult {
            result,
            used_new_resolve,
        }
    }
}

/// Resolves macro calls by walking the macro definitions and imports preceding the call in
/// lexical order.
struct MacroResolver<'a, 'p> {
    db: &'a RoverDb,
    processor: &'a mut RsResolveProcessor<'p>,
    path: PsiNode<RsPath>,
    visitor: MacroResolvingVisitor,
}

impl<'a, 'p> MacroResolver<'a, 'p> {
    fn process_macros_in_lexical_order_upward_from(
        db: &'a RoverDb,
        path: &PsiNode<RsPath>,
        ignore_legacy_macros: bool,
        processor: &'a mut RsResolveProcessor<'p>,
    ) -> MacroResolveResult {
        let mut resolver = MacroResolver {
            db,
            processor,
            path: path.clone(),
            visitor: MacroResolvingVisitor::new(true, ignore_legacy_macros),
        };
        resolver.process_macros_in_lexical_order_upward(path.upcast())
    }

    fn process_macros_in_lexical_order_upward(
        &mut self,
        start_element: PsiNode<RsNode>,
    ) -> MacroResolveResult {
        let result = self.process_scopes_in_lexical_order_upward(start_element.clone());
        if result.result || result.used_new_resolve {
            return result;
        }

        if self.process_remained_exported_macros() {
            return MacroResolveResult::TRUE;
        }

        let crate_root = start_element
            .context_or_self::<AnyRsElement>(self.db)
            .and_then(|it| it.crate_root(self.db));
        let Some(AnyRsMod::File(crate_root)) = crate_root else {
            return MacroResolveResult::FALSE;
        };
        let exported_macros = exported_macros_as_scope_entries(self.db, &RsFile::new(crate_root));
        MacroResolveResult::new(
            process_all_scope_entries(&exported_macros, self.processor),
            false,
        )
    }

    /// Passes the macros visible after `item` to the processor.
    fn visit(&mut self, item: &PsiNode<RsNode>) -> bool {
        let db = self.db;
        let processor = &mut *self.processor;
        self.visitor.process_macros(db, item, &mut |it| {
            processor.process_named_element(db, &it, MACROS)
        })
    }

    /// Processes the left siblings of the element, then the left siblings of the parent
    /// (without the parent itself) and so on until the root (file), then goes up to the module
    /// declaration of the file (`mod foo;`) and processes its siblings, and so on until the
    /// crate root.
    fn process_scopes_in_lexical_order_upward(
        &mut self,
        start_element: PsiNode<RsNode>,
    ) -> MacroResolveResult {
        match start_element.stub(self.db) {
            Some(stub) => self.stub_based_process_scopes_in_lexical_order_upward(stub),
            None => self.psi_based_process_scopes_in_lexical_order_upward(start_element),
        }
    }

    fn psi_based_process_scopes_in_lexical_order_upward(
        &mut self,
        element: PsiNode<RsNode>,
    ) -> MacroResolveResult {
        let db = self.db;
        let mut element = element;
        loop {
            if let Some(result) = self.try_process_all_macros_using_new_resolve(&element) {
                return result;
            }

            for sibling in element.syntax(db).siblings(Direction::Prev).skip(1) {
                if self.visit(&PsiNode::new(RsNode::from(sibling))) {
                    return MacroResolveResult::TRUE;
                }
            }

            // ```
            // //- main.rs
            // macro_rules! foo { ... }
            // bar! { foo!(); } // expands to `foo!();` macro call
            // ```
            // If the `bar!` macro call is expanded to the macro call `foo!` and then the `foo`
            // macro is resolved, both the parent and the context of the `foo!` macro call are
            // "main.rs". But the macro definition before the `bar!` macro call must be
            // processed, so the macro call is used as a "parent".
            let expanded_from = element.expanded_from(db);
            if let Some(AnyRsPossibleMacroCall::MacroCall(call)) = &expanded_from
                && self.process_expanded_from(call)
            {
                return MacroResolveResult::TRUE;
            }
            let context = match expanded_from {
                Some(expanded_from) => expanded_from.psi(),
                None => match element.context(db) {
                    Some(context) => context,
                    None => return MacroResolveResult::FALSE,
                },
            };
            if let Some(file) = context.cast::<RsFileNode>() {
                let Some(declaration) = file_declaration(db, &file) else {
                    return MacroResolveResult::FALSE;
                };
                return self.process_scopes_in_lexical_order_upward(declaration.upcast());
            }
            if element.parent(db).as_ref() != Some(&context) {
                return self.process_scopes_in_lexical_order_upward(context);
            }
            element = context;
        }
    }

    fn stub_based_process_scopes_in_lexical_order_upward(
        &mut self,
        element: StubRef,
    ) -> MacroResolveResult {
        let db = self.db;
        let mut element = element;
        loop {
            let Some(psi) = element.psi::<RsNode>() else {
                return MacroResolveResult::FALSE;
            };
            if let Some(result) = self.try_process_all_macros_using_new_resolve(&psi) {
                return result;
            }

            let Some(parent_stub) = element.parent() else {
                return MacroResolveResult::FALSE;
            };
            for sibling in parent_stub.children() {
                if sibling.id() == element.id() {
                    break;
                }
                if let Some(sibling) = sibling.psi::<RsNode>()
                    && self.visit(&sibling)
                {
                    return MacroResolveResult::TRUE;
                }
            }

            // See the comment in `psi_based_process_scopes_in_lexical_order_upward`.
            let expanded_from = psi.expanded_from(db);
            if let Some(AnyRsPossibleMacroCall::MacroCall(call)) = &expanded_from
                && self.process_expanded_from(call)
            {
                return MacroResolveResult::TRUE;
            }
            let parent_stub_psi = parent_stub.psi::<RsNode>();
            let parent_psi = match expanded_from {
                Some(expanded_from) => expanded_from.psi(),
                None => match &parent_stub_psi {
                    Some(parent_stub_psi) => parent_stub_psi.clone(),
                    None => return MacroResolveResult::FALSE,
                },
            };
            if let Some(file) = parent_psi.cast::<RsFileNode>() {
                let Some(declaration) = file_declaration(db, &file) else {
                    return MacroResolveResult::FALSE;
                };
                return self.process_scopes_in_lexical_order_upward(declaration.upcast());
            }
            if parent_stub_psi.as_ref() != Some(&parent_psi) {
                return self.process_scopes_in_lexical_order_upward(parent_psi);
            }
            element = parent_stub;
        }
    }

    /// Macros often invoke themselves recursively. If the expansion of `foo` contains a `foo`
    /// macro call, it is the same macro as the calling one, whose resolve result is already
    /// cached, so the result is taken from the cache directly.
    fn process_expanded_from(&mut self, expanded_from: &PsiNode<RsMacroCall>) -> bool {
        let db = self.db;
        let Some(path) = expanded_from.path(db) else {
            return false;
        };
        if path.qualifier(db).is_none() {
            let Some(resolved) = RsMacroPathReferenceImpl::new(path).resolve_if_cached(db) else {
                return false;
            };
            if self
                .processor
                .process_simple(&expanded_from.macro_name(db), MACROS, resolved)
            {
                return true;
            }
        }
        false
    }

    /// Uses the new resolve if `element` is a top-level item or expanded from a top-level
    /// macro call.
    fn try_process_all_macros_using_new_resolve(
        &mut self,
        element: &PsiNode<RsNode>,
    ) -> Option<MacroResolveResult> {
        if !AnyRsElement::can_cast(element.raw_kind()) {
            return None;
        }
        // Only top-level elements are interesting.
        let scope = AnyRsItemsOwner::from_psi_node(element.context(self.db)?)?;
        let result = process_macros(self.db, &scope, &mut *self.processor, &self.path);
        if !AnyRsMod::can_cast(scope.raw_kind()) && !result {
            // The parent scopes have to be searched.
            return None;
        }
        Some(MacroResolveResult::new(result, true))
    }

    fn process_remained_exported_macros(&mut self) -> bool {
        let db = self.db;
        for use_item in &self.visitor.use_items {
            let entries = collect_macros_imported_with_use_item(
                db,
                use_item,
                &self.visitor.exporting_macros_crates,
            );
            if process_all_scope_entries(&entries, self.processor) {
                return true;
            }
        }
        false
    }
}

/// Collects the `macro_rules!` macros visible after an item: the macro itself, the macros of
/// `#[macro_use]` modules and crates; remembers `use` items and `extern crate`s that can
/// import macros.
struct MacroResolvingVisitor {
    reverse: bool,
    ignore_legacy_macros: bool,
    exporting_macros_crates: FxHashMap<SmolStr, AnyRsMod>,
    use_items: Vec<PsiNode<RsUseItem>>,
    visitor_result: bool,
}

impl MacroResolvingVisitor {
    fn new(reverse: bool, ignore_legacy_macros: bool) -> MacroResolvingVisitor {
        MacroResolvingVisitor {
            reverse,
            ignore_legacy_macros,
            exporting_macros_crates: FxHashMap::default(),
            use_items: Vec::new(),
            visitor_result: false,
        }
    }

    fn process_macros(
        &mut self,
        db: &RoverDb,
        item: &PsiNode<RsNode>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) -> bool {
        match item.kind() {
            SyntaxKind::MACRO => {
                if let Some(item) = item.cast::<RsMacro>() {
                    self.visit_macro(db, &item, processor);
                }
            }
            SyntaxKind::MOD_ITEM => {
                if let Some(item) = item.cast::<RsModItem>() {
                    self.visit_mod_item(db, &item, processor);
                }
            }
            SyntaxKind::MOD_DECL_ITEM => {
                if let Some(item) = item.cast::<RsModDeclItem>() {
                    self.visit_mod_decl_item(db, &item, processor);
                }
            }
            SyntaxKind::EXTERN_CRATE_ITEM => {
                if let Some(item) = item.cast::<RsExternCrateItem>() {
                    self.visit_extern_crate_item(db, &item, processor);
                }
            }
            SyntaxKind::USE_ITEM => {
                if let Some(item) = item.cast::<RsUseItem>() {
                    self.visit_use_item(&item);
                }
            }
            _ => {}
        }
        self.visitor_result
    }

    fn visit_macro(
        &mut self,
        _db: &RoverDb,
        item: &PsiNode<RsMacro>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) {
        if self.ignore_legacy_macros {
            return;
        }
        self.visitor_result = processor(item.clone().into());
    }

    fn visit_mod_item(
        &mut self,
        db: &RoverDb,
        item: &PsiNode<RsModItem>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) {
        if self.ignore_legacy_macros {
            return;
        }
        if item.has_macro_use(db) && item.exists_after_expansion_self(db) {
            let elements = Self::visible_macros(db, &AnyRsItemsOwner::from(item.clone()));
            self.visitor_result = self.process_all_ordered(&elements, processor);
        }
    }

    fn visit_mod_decl_item(
        &mut self,
        db: &RoverDb,
        item: &PsiNode<RsModDeclItem>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) {
        if self.ignore_legacy_macros {
            return;
        }
        if item.has_macro_use(db) && item.exists_after_expansion_self(db) {
            let Some(mod_) = item
                .reference(db)
                .and_then(|it| it.resolve(db))
                .and_then(|it| it.cast::<AnyRsMod>())
            else {
                return;
            };
            let elements = Self::visible_macros(db, &AnyRsItemsOwner::from(mod_));
            self.visitor_result = self.process_all_ordered(&elements, processor);
        }
    }

    fn visit_extern_crate_item(
        &mut self,
        db: &RoverDb,
        item: &PsiNode<RsExternCrateItem>,
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) {
        if !item.exists_after_expansion_self(db) {
            return;
        }
        let Some(mod_) = item
            .reference(db)
            .and_then(|it| it.resolve(db))
            .and_then(|it| RsFile::from_psi_node(it.psi()))
        else {
            return;
        };
        if item.has_macro_use(db) {
            // With `#[macro_use]`, all macros exported from the crate can be used.
            self.visitor_result = Self::process_all(&exported_macros(db, &mod_), processor);
        } else if let Some(reexported_macros) = reexported_macros(db, item) {
            // Otherwise only the macros reexported via `#[macro_reexport]` (the old way)...
            let reexported_macros = reexported_macros
                .into_iter()
                .map(AnyRsNamedElement::from)
                .collect::<Vec<_>>();
            self.visitor_result = Self::process_all(&reexported_macros, processor);
        } else {
            // ...or imported by `use` items (the new way) can be used.
            self.exporting_macros_crates
                .insert(item.name_with_alias(db), mod_.into());
        }
    }

    fn visit_use_item(&mut self, item: &PsiNode<RsUseItem>) {
        // Cfg attributes are evaluated later.
        self.use_items.push(item.clone());
    }

    fn process_all_ordered(
        &self,
        elements: &[AnyRsNamedElement],
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) -> bool {
        if self.reverse {
            elements.iter().rev().any(|it| processor(it.clone()))
        } else {
            Self::process_all(elements, processor)
        }
    }

    /// The legacy macros visible at the end of `scope`, cached until the next structure change.
    fn visible_macros(db: &RoverDb, scope: &AnyRsItemsOwner) -> Arc<Vec<AnyRsNamedElement>> {
        let key = CacheKey::new(VISIBLE_MACROS, scope.node_key());
        let deps =
            rust_structure_or_any_psi_modification_tracker(db, scope).with_tree(scope.tree_id());
        db.cached(key, deps, || {
            let mut visible_macros = Vec::new();
            let mut visitor = MacroResolvingVisitor::new(false, false);
            for item in scope.items_and_macros(db) {
                visitor.process_macros(db, &item.psi(), &mut |it| {
                    visible_macros.push(it);
                    false
                });
            }
            Arc::new(visible_macros)
        })
    }

    fn process_all(
        elements: &[AnyRsNamedElement],
        processor: &mut dyn FnMut(AnyRsNamedElement) -> bool,
    ) -> bool {
        elements.iter().any(|it| processor(it.clone()))
    }
}

fn exported_macros(db: &RoverDb, scope: &RsFile) -> Vec<AnyRsNamedElement> {
    exported_macros_as_scope_entries(db, scope)
        .iter()
        .filter_map(|it| AnyRsNamedElement::from_psi_node(it.element().psi()))
        .collect()
}

/// Scope entries are needed because custom derive procedural macros definitions have a name
/// different from the name of the defined macro:
///
/// ```rust,ignore
/// #[proc_macro_derive(ProcMacroName)]
/// pub fn example_proc_macro(item: TokenStream) -> TokenStream { item }
/// ```
///
/// The definition function is named `example_proc_macro`, but the defined macro is named
/// `ProcMacroName`.
fn exported_macros_as_scope_entries(db: &RoverDb, scope: &RsFile) -> Arc<Vec<AnyScopeEntry>> {
    if !scope.psi_node().is_crate_root(db) {
        tracing::warn!("`{:?}` should be crate root", scope.path(db));
        return Arc::new(Vec::new());
    }
    let key = CacheKey::new(EXPORTED_MACROS, scope.node_key());
    let deps = rust_structure_or_any_psi_modification_tracker(db, scope).with_tree(scope.tree_id());
    db.cached(key, deps, || Arc::new(exported_macros_internal(db, scope)))
}

fn exported_macros_internal(db: &RoverDb, scope: &RsFile) -> Vec<AnyScopeEntry> {
    // Proc-macro crates are allowed to export only procedural macros.
    if scope.containing_crate(db).kind().is_proc_macro() {
        return scope
            .stub_children_of_type::<PsiNode<RsFunction>>(db)
            .iter()
            .filter_map(|it| as_proc_macro_definition(db, it))
            .collect();
    }

    let all_exported_macros = RsMacroIndex::all_exported_macros(db);
    let mut result = all_exported_macros
        .get(&AnyRsMod::from(scope.clone()))
        .map(|it| to_scope_entries(db, it))
        .unwrap_or_default();

    let mut exporting_macros_crates = FxHashMap::default();

    for item in scope.stub_children_of_type::<PsiNode<RsExternCrateItem>>(db) {
        if !item.exists_after_expansion_self(db) {
            continue;
        }
        match reexported_macros(db, &item) {
            Some(reexported_macros) => result.extend(to_scope_entries(db, &reexported_macros)),
            None => {
                let Some(mod_) = item
                    .reference(db)
                    .and_then(|it| it.resolve(db))
                    .and_then(|it| it.cast::<AnyRsMod>())
                else {
                    continue;
                };
                exporting_macros_crates.insert(item.name_with_alias(db), mod_);
            }
        }
    }

    if let Some(implicit_stdlib_crate) = implicit_stdlib_crate(db, scope) {
        exporting_macros_crates.insert(
            SmolStr::new(implicit_stdlib_crate.name),
            implicit_stdlib_crate.crate_root.into(),
        );
    }

    if !exporting_macros_crates.is_empty() {
        for use_item in scope.stub_children_of_type::<PsiNode<RsUseItem>>(db) {
            // Only public use items can reexport macros.
            if !use_item.is_public(db) {
                continue;
            }
            result.extend(collect_macros_imported_with_use_item(
                db,
                &use_item,
                &exporting_macros_crates,
            ));
        }
    }
    result
}

fn as_proc_macro_definition(db: &RoverDb, item: &PsiNode<RsFunction>) -> Option<AnyScopeEntry> {
    let macro_name = item.proc_macro_name(db)?;
    Some(SimpleScopeEntry::new(macro_name, item.clone().into(), MACROS).into())
}

fn to_scope_entries(db: &RoverDb, macros: &[PsiNode<RsMacro>]) -> Vec<AnyScopeEntry> {
    macros
        .iter()
        .filter_map(|item| {
            let name = item.name(db)?;
            Some(SimpleScopeEntry::new(name, item.clone().into(), MACROS).into())
        })
        .collect()
}

/// The macros re-exported from the extern crate via the `#[macro_reexport]` attribute, or
/// `None` if the item doesn't have the attribute.
fn reexported_macros(
    db: &RoverDb,
    item: &PsiNode<RsExternCrateItem>,
) -> Option<Vec<PsiNode<RsMacro>>> {
    let macro_reexport_attr = item.find_outer_attr(db, "macro_reexport")?;
    let Some(meta_item_args) = macro_reexport_attr
        .meta_item(db)
        .and_then(|it| it.meta_item_args(db))
    else {
        return Some(Vec::new());
    };
    let exporting_macro_names = meta_item_args
        .meta_item_list(db)
        .into_iter()
        .filter_map(|it| it.name(db))
        .collect::<Vec<_>>();
    let Some(mod_) = item
        .reference(db)
        .and_then(|it| it.resolve(db))
        .and_then(|it| RsFile::from_psi_node(it.psi()))
    else {
        return Some(Vec::new());
    };
    let name_to_exported_macro = exported_macros(db, &mod_)
        .into_iter()
        .filter_map(|it| {
            let macro_ = it.cast::<PsiNode<RsMacro>>()?;
            Some((macro_.name(db)?, macro_))
        })
        .collect::<FxHashMap<_, _>>();
    Some(
        exporting_macro_names
            .iter()
            .filter_map(|it| name_to_exported_macro.get(it).cloned())
            .collect(),
    )
}

/// Path resolution isn't performed during macro resolve (it can recursively perform macro
/// resolve and so be slow and incorrect). A macro is assumed to be imported only by a
/// 2-segment path (`foo::bar`), where the first segment is the name of the crate (maybe
/// aliased) and the second segment is the name of the macro.
fn collect_macros_imported_with_use_item(
    db: &RoverDb,
    use_item: &PsiNode<RsUseItem>,
    exporting_macros_crates: &FxHashMap<SmolStr, AnyRsMod>,
) -> Vec<AnyScopeEntry> {
    let Some(root) = use_item.use_speck(db) else {
        return Vec::new();
    };
    let two_segment_paths = collect_two_segment_paths(db, &root);

    // Cfg is checked only if there are interesting paths.
    if two_segment_paths.is_empty() || !use_item.exists_after_expansion_self(db) {
        return Vec::new();
    }

    let mut result = Vec::new();
    for TwoSegmentPath {
        left_segment: crate_name,
        right_segment: macro_name,
    } in &two_segment_paths
    {
        let Some(crate_name_text) = crate_name.reference_name(db) else {
            continue;
        };
        let crate_root = match exporting_macros_crates.get(&crate_name_text) {
            Some(AnyRsMod::File(file)) => Some(RsFile::new(file.clone())),
            _ => find_dependency_crate_by_name_path(db, use_item, crate_name),
        };
        let Some(crate_root) = crate_root else {
            continue;
        };
        let exported_macros = exported_macros_as_scope_entries(db, &crate_root);
        match macro_name {
            None => result.extend(exported_macros.iter().cloned()),
            Some(macro_name) => result.extend(
                exported_macros
                    .iter()
                    .filter(|it| it.name() == macro_name.as_str())
                    .cloned(),
            ),
        }
    }
    result
}

/// A path of 2 segments `foo::bar`. For a wildcard `foo::*` path `right_segment` is `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TwoSegmentPath {
    left_segment: PsiNode<RsPath>,
    right_segment: Option<SmolStr>,
}

/// For `use foo::{bar, baz::quux, spam::{eggs}}` returns only `[foo::bar]`.
fn collect_two_segment_paths(
    db: &RoverDb,
    root_speck: &PsiNode<RsUseSpeck>,
) -> Vec<TwoSegmentPath> {
    fn go(db: &RoverDb, speck: &PsiNode<RsUseSpeck>, result: &mut Vec<TwoSegmentPath>) {
        let star_import = speck.is_star_import(db);
        let path = speck.path(db);
        let qualifier = path
            .as_ref()
            .and_then(|it| it.qualifier(db))
            .or_else(|| RsUseSpeckExt::qualifier(speck, db));
        let group = speck.use_group(db);
        if path.is_some()
            && qualifier
                .as_ref()
                .is_some_and(|it| it.qualifier(db).is_some())
        {
            return;
        }
        let first_segment = qualifier.clone().or_else(|| path.clone());
        let last_segment = path.clone().or_else(|| qualifier.clone());
        if first_segment
            .as_ref()
            .is_some_and(|it| it.path_kind(db) != PathKind::Identifier)
        {
            return;
        }
        match (group, first_segment) {
            (None, Some(first_segment)) if path.is_some() || star_import => {
                if Some(&first_segment) != last_segment.as_ref() && star_import {
                    return;
                }
                let right_segment = if star_import {
                    None
                } else {
                    match path.and_then(|it| it.reference_name(db)) {
                        Some(name) => Some(name),
                        None => return,
                    }
                };
                result.push(TwoSegmentPath {
                    left_segment: first_segment,
                    right_segment,
                });
            }
            (Some(group), first_segment) if first_segment == last_segment => {
                for speck in group.use_speck_list(db) {
                    go(db, &speck, result);
                }
            }
            _ => {}
        }
    }

    let mut result = Vec::new();
    go(db, root_speck, &mut result);
    result
}
