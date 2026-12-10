//! Call hierarchy: the functions calling a function or a closure, and the functions and
//! closures it calls.
//!
//! Calls through a trait method (on a generic parameter, a trait object or by a `Trait::method`
//! path) are told apart from calls of a concrete implementation, and the callers of a trait
//! method show up for its declaration as well as for each implementation. Callers are searched
//! in the crate of the callee and the crates depending on it only.

use indexmap::IndexMap;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::crate_::{CratePersistentId, CrateRef};
use rover_core::macros::{RsExpandedElementSyntaxTokenExt, name_identifier};
use rover_core::psi::element::{AnyRsElement, AnyRsItemElement, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAbstractable, RsAbstractableExt, RsAbstractableOwner, RsElementExt, RsFunctionExt,
    RsPossibleMacroCallExt,
};
use rover_core::resolve::ref_::{RsReference, reference_of};
use rover_core::resolve2::DefMapServiceExt;
use rover_core::types::ExtensionsRsExprExt;
use rover_core::types::ty::TyKind;
use rover_db::files::FileKind;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsDotExpr, RsFunction, RsLambdaExpr, RsLetDecl, RsMacroCall, RsMethodCall,
    RsPatBinding, RsPath,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken, TokenAtOffset};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::framework::{FilePosition, FileRange};

/// What a call hierarchy is built for: a function or a closure.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CallHierarchyItem {
    /// A free function, an associated function or a method, of an impl or of a trait.
    Function(PsiNode<RsFunction>),
    Closure(PsiNode<RsLambdaExpr>),
}

impl CallHierarchyItem {
    pub fn element(&self) -> AnyRsElement {
        match self {
            CallHierarchyItem::Function(function) => AnyRsElement::Function(function.clone()),
            CallHierarchyItem::Closure(closure) => AnyRsElement::LambdaExpr(closure.clone()),
        }
    }

    /// The variable a closure is assigned to, by `let name = |..| ..;`.
    pub fn closure_binding(&self, db: &RoverDb) -> Option<PsiNode<RsPatBinding>> {
        let CallHierarchyItem::Closure(closure) = self else {
            return None;
        };
        let let_decl = closure.parent(db)?.cast::<RsLetDecl>()?;
        let pat = let_decl.syntax_node(db).pat()?;
        let binding = pat
            .syntax()
            .children()
            .find_map(RsPatBinding::cast)
            .filter(|_| pat.syntax().kind() == SyntaxKind::PAT_IDENT.raw())?;
        Some(PsiNode::new(binding))
    }

    /// The name of the function, or of the variable of a closure.
    pub fn name(&self, db: &RoverDb) -> SmolStr {
        let name = match self {
            CallHierarchyItem::Function(function) => function
                .syntax_node(db)
                .identifier()
                .map(|identifier| SmolStr::new(identifier.text())),
            CallHierarchyItem::Closure(_) => self
                .closure_binding(db)
                .and_then(|binding| binding.syntax_node(db).identifier())
                .map(|identifier| SmolStr::new(identifier.text())),
        };
        name.unwrap_or_else(|| SmolStr::new_static("{closure}"))
    }

    /// Where the item is presented: the name of a function or of the variable of a closure,
    /// the parameters of other closures.
    pub fn focus_token(&self, db: &RoverDb) -> Option<SyntaxToken> {
        match self {
            CallHierarchyItem::Function(_) => name_identifier(db, &self.element().psi()),
            CallHierarchyItem::Closure(closure) => match self.closure_binding(db) {
                Some(binding) => binding.syntax_node(db).identifier(),
                None => closure.syntax(db).first_token(),
            },
        }
    }

    /// The body whose calls are the outgoing calls of the item.
    fn body(&self, db: &RoverDb) -> Option<SyntaxNode> {
        match self {
            CallHierarchyItem::Function(function) => Some(function.block(db)?.syntax(db)),
            CallHierarchyItem::Closure(closure) => {
                Some(closure.syntax_node(db).expr()?.syntax().clone())
            }
        }
    }

    fn from_resolved(db: &RoverDb, element: &AnyRsElement) -> Option<CallHierarchyItem> {
        match element {
            AnyRsElement::Function(function) => Some(CallHierarchyItem::Function(function.clone())),
            AnyRsElement::LambdaExpr(closure) => Some(CallHierarchyItem::Closure(closure.clone())),
            AnyRsElement::PatBinding(binding) => closure_of_binding(db, binding),
            _ => None,
        }
    }
}

/// How a call reaches the function it is listed for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CallDispatch {
    /// The call is resolved to the function itself.
    Direct,
    /// The call is resolved to this trait method: on a generic parameter, a trait object or by a
    /// `Trait::method` path, the implementation is chosen by the type the call is made on.
    Trait(PsiNode<RsFunction>),
    /// The call is resolved to this implementation of the trait method the hierarchy is built
    /// for.
    Implementation(PsiNode<RsFunction>),
}

/// The calls of one caller (incoming calls) or of one callee (outgoing calls).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HierarchyCall {
    /// The caller or the callee.
    pub item: CallHierarchyItem,
    pub dispatch: CallDispatch,
    /// The names at the call sites; calls in macro expansions are at the macro calls.
    pub ranges: Vec<FileRange>,
}

/// The functions and closures at `position`: declared there, or called there.
pub fn call_hierarchy_items(db: &RoverDb, position: FilePosition) -> Vec<CallHierarchyItem> {
    let Some(root) = db.rust_syntax(position.file_id) else {
        return Vec::new();
    };
    let Some(token) = token_at(&root, position.offset) else {
        return Vec::new();
    };
    let Some(parent) = token.parent() else {
        return Vec::new();
    };
    if is_name_of(&token, &parent) {
        if let Some(function) = RsFunction::cast(parent.clone()) {
            return vec![CallHierarchyItem::Function(PsiNode::new(function))];
        }
        if let Some(binding) = RsPatBinding::cast(parent.clone())
            && let Some(closure) = closure_of_binding(db, &PsiNode::new(binding))
        {
            return vec![closure];
        }
    }
    for node in token.parent_ancestors() {
        if let Some(closure) = RsLambdaExpr::cast(node.clone())
            && closure
                .expr()
                .is_none_or(|body| token.text_range().end() <= body.syntax().text_range().start())
        {
            return vec![CallHierarchyItem::Closure(PsiNode::new(closure))];
        }
        let element = PsiNode::new(RsNode::from(node.clone()));
        if let Some(reference) = reference_of(db, &element)
            && let Some(range) = reference
                .range_in_element(db)
                .checked_add(node.text_range().start())
            && range.contains_range(token.text_range())
        {
            let mut items: Vec<CallHierarchyItem> = Vec::new();
            for resolved in reference.multi_resolve(db) {
                if let Some(item) = CallHierarchyItem::from_resolved(db, &resolved)
                    && !items.contains(&item)
                {
                    items.push(item);
                }
            }
            return items;
        }
        if AnyRsItemElement::can_cast(node.kind()) {
            break;
        }
    }
    Vec::new()
}

/// The functions calling `item`, grouped by caller and by how the calls reach `item`, in the
/// order of the first call.
pub fn incoming_calls(db: &RoverDb, item: &CallHierarchyItem) -> Vec<HierarchyCall> {
    let (targets, roots) = match item {
        CallHierarchyItem::Function(function) => {
            let targets = incoming_targets(db, function);
            let scope = targets
                .iter()
                .map(|(target, _)| rdeps_search_scope(db, target))
                .reduce(union_scope);
            let name = item.name(db);
            let roots = scope.map_or_else(Vec::new, |scope| scope_roots(db, &scope, &name));
            (targets, roots)
        }
        CallHierarchyItem::Closure(closure) => {
            let Some(binding) = item.closure_binding(db) else {
                return Vec::new();
            };
            let Some(root) = closure
                .ancestors(db)
                .find(|node| node.kind() == SyntaxKind::BLOCK)
                .and_then(|block| block.try_syntax(db))
            else {
                return Vec::new();
            };
            (
                vec![(AnyRsElement::PatBinding(binding), CallDispatch::Direct)],
                vec![root],
            )
        }
    };
    let mut calls = Calls::default();
    search_calls(db, item, &targets, &roots, &mut calls);
    let mut calls = calls.finish();
    calls.sort_by_key(|call| {
        call.ranges
            .first()
            .map(|range| (range.file_id, range.range.start()))
    });
    calls
}

/// The functions and closures `item` calls, grouped by callee and by how the calls reach it,
/// in the order of the first call. Calls in closures and in the expansions of macro calls of
/// the body count, calls in nested items do not.
pub fn outgoing_calls(db: &RoverDb, item: &CallHierarchyItem) -> Vec<HierarchyCall> {
    let mut calls = Calls::default();
    if let Some(body) = item.body(db) {
        walk_calls(db, &body, false, &mut |call| {
            for resolved in call.reference.multi_resolve(db) {
                let Some(callee) = CallHierarchyItem::from_resolved(db, &resolved) else {
                    continue;
                };
                let dispatch = match &callee {
                    CallHierarchyItem::Function(function) => dispatch_of(db, function, &call.node),
                    CallHierarchyItem::Closure(_) => CallDispatch::Direct,
                };
                if let Some(range) = call.range(db) {
                    calls.add(callee, dispatch, range);
                }
            }
        });
    }
    calls.finish()
}

/// The files of the crate of `element` and of the crates depending on it, directly or not:
/// the only places that can call it. All files if the crate is not known.
pub fn rdeps_search_scope(db: &RoverDb, element: &AnyRsElement) -> GlobalSearchScope {
    let crate_ = element.containing_crate(db);
    if crate_.is_fake() {
        return GlobalSearchScope::All;
    }
    let Some(crate_id) = crate_.id() else {
        return GlobalSearchScope::All;
    };
    let mut seen: FxHashSet<CratePersistentId> = FxHashSet::default();
    seen.insert(crate_id);
    let mut queue: Vec<CrateRef> = vec![crate_];
    let mut crate_ids = vec![crate_id];
    while let Some(crate_) = queue.pop() {
        for dependent in crate_.reverse_dependencies() {
            if let Some(id) = dependent.id()
                && seen.insert(id)
            {
                crate_ids.push(id);
                queue.push(dependent);
            }
        }
    }
    let def_maps = db
        .def_map_service()
        .get_or_update_if_needed_list(db, &crate_ids);
    let mut files: FxHashSet<FileId> = FxHashSet::default();
    for def_map in def_maps.values().flatten() {
        files.extend(def_map.file_infos.read().keys().copied());
    }
    if files.is_empty() {
        return GlobalSearchScope::All;
    }
    GlobalSearchScope::files(files)
}

/// The elements whose call sites are the incoming calls of `function`, with how the calls
/// reach it: the function itself, the trait method it implements, and the implementations of a
/// trait method.
fn incoming_targets(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
) -> Vec<(AnyRsElement, CallDispatch)> {
    let element = AnyRsElement::Function(function.clone());
    match function.owner(db) {
        RsAbstractableOwner::Trait(_) => {
            let mut targets = vec![(element, CallDispatch::Trait(function.clone()))];
            for implementation in function.search_for_implementations(db) {
                if let AnyRsAbstractable::Function(implementation) = implementation {
                    targets.push((
                        AnyRsElement::Function(implementation.clone()),
                        CallDispatch::Implementation(implementation),
                    ));
                }
            }
            targets
        }
        RsAbstractableOwner::Impl {
            is_inherent: false, ..
        } => {
            let mut targets = vec![(element, CallDispatch::Direct)];
            if let Some(AnyRsAbstractable::Function(super_item)) = function.super_item(db) {
                targets.push((
                    AnyRsElement::Function(super_item.clone()),
                    CallDispatch::Trait(super_item),
                ));
            }
            targets
        }
        _ => vec![(element, CallDispatch::Direct)],
    }
}

/// Adds the calls of `targets`, named like `item`, in `roots`: the call sites of the
/// occurrences of the name, and the call sites in the expansions of macro calls whose unparsed
/// arguments mention the name.
///
/// A call resolved to a trait method on a concrete type calls the default implementation of
/// the method in the trait: it is a direct call of the trait method, and no call of the
/// implementations of other types.
fn search_calls(
    db: &RoverDb,
    item: &CallHierarchyItem,
    targets: &[(AnyRsElement, CallDispatch)],
    roots: &[SyntaxNode],
    calls: &mut Calls,
) {
    let name = item.name(db);
    let name = name.as_str();
    let item_element = item.element();
    let mut expanded: FxHashSet<SyntaxNode> = FxHashSet::default();
    let mut add_site = |site: CallSite| {
        if site.name().is_none_or(|it| bare_name(it.text()) != name) {
            return;
        }
        let resolved = site.reference.multi_resolve(db);
        for (target, dispatch) in targets {
            if !resolved.contains(target) {
                continue;
            }
            let dispatch = match dispatch {
                CallDispatch::Trait(method) => match dispatch_of(db, method, &site.node) {
                    CallDispatch::Direct if *target != item_element => continue,
                    dispatch => dispatch,
                },
                dispatch => dispatch.clone(),
            };
            let psi = PsiNode::new(RsNode::from(site.node.clone()));
            if let Some(caller) = enclosing_function(db, &psi)
                && let Some(range) = site.range(db)
            {
                calls.add(CallHierarchyItem::Function(caller), dispatch, range);
            }
        }
    };
    for root in roots {
        let text = root.text();
        let root_start = root.text_range().start();
        for (index, _) in text.match_indices(name) {
            let offset = root_start + TextSize::new(index as u32);
            let Some(token) = root.token_at_offset(offset).right_biased() else {
                continue;
            };
            if bare_name(token.text()) != name
                || token.text_range().end() != offset + TextSize::of(name)
            {
                continue;
            }
            let macro_call = token
                .parent_ancestors()
                .find(|node| node.kind() == SyntaxKind::MACRO_ARGUMENT.raw())
                .and_then(|argument| RsMacroCall::cast(argument.parent()?));
            if let Some(macro_call) = macro_call {
                if expanded.insert(macro_call.syntax().clone()) {
                    for element in expansion_roots(db, &macro_call) {
                        walk_calls(db, &element, true, &mut add_site);
                    }
                }
                continue;
            }
            let Some(node) = token.parent() else {
                continue;
            };
            if is_call_site(&node)
                && let Some(reference) = reference_of(db, &PsiNode::new(RsNode::from(node.clone())))
            {
                add_site(CallSite { node, reference });
            }
        }
    }
}

fn bare_name(text: &str) -> &str {
    text.strip_prefix("r#").unwrap_or(text)
}

fn union_scope(left: GlobalSearchScope, right: GlobalSearchScope) -> GlobalSearchScope {
    match (left, right) {
        (GlobalSearchScope::Files(left), GlobalSearchScope::Files(right)) => {
            GlobalSearchScope::files(left.iter().chain(right.iter()).copied())
        }
        _ => GlobalSearchScope::All,
    }
}

/// The syntax trees of the Rust files of `scope` whose text contains `word`.
fn scope_roots(db: &RoverDb, scope: &GlobalSearchScope, word: &str) -> Vec<SyntaxNode> {
    let mut files = db.files().file_ids();
    files.sort();
    files
        .into_iter()
        .filter(|&file_id| {
            db.file_data(file_id).is_some_and(|data| {
                data.kind() == FileKind::Rust && scope.contains(file_id, data.source_root())
            }) && db
                .file_text(file_id)
                .is_some_and(|text| text.contains(word))
        })
        .filter_map(|file_id| db.rust_syntax(file_id))
        .collect()
}

/// A call site: a call of a path, or a method call.
struct CallSite {
    node: SyntaxNode,
    reference: Box<dyn RsReference>,
}

impl CallSite {
    /// The called name.
    fn name(&self) -> Option<SyntaxToken> {
        match SyntaxKind::from_raw(self.node.kind())? {
            SyntaxKind::METHOD_CALL => RsMethodCall::cast(self.node.clone())?.identifier(),
            SyntaxKind::PATH => RsPath::cast(self.node.clone())?.identifier(),
            _ => None,
        }
    }

    /// The range of the called name, in the source the call is written in.
    fn range(&self, db: &RoverDb) -> Option<FileRange> {
        let range = self
            .reference
            .range_in_element(db)
            .checked_add(self.node.text_range().start())?;
        source_range(db, &self.node, range)
    }
}

/// Calls `f` for the call sites in `root`, its closures and the expansions of its macro calls.
/// Nested items are skipped unless `with_items`.
fn walk_calls(db: &RoverDb, root: &SyntaxNode, with_items: bool, f: &mut dyn FnMut(CallSite)) {
    let mut stack = vec![root.clone()];
    while let Some(node) = stack.pop() {
        if !with_items && node != *root && AnyRsItemElement::can_cast(node.kind()) {
            continue;
        }
        if is_call_site(&node)
            && let Some(reference) = reference_of(db, &PsiNode::new(RsNode::from(node.clone())))
        {
            f(CallSite {
                node: node.clone(),
                reference,
            });
        }
        if let Some(call) = RsMacroCall::cast(node.clone())
            && call.macro_argument().is_some()
        {
            stack.extend(expansion_roots(db, &call).into_iter().rev());
            continue;
        }
        let children: Vec<SyntaxNode> = node.children().collect();
        stack.extend(children.into_iter().rev());
    }
}

/// The elements expanded from a macro call whose argument is not parsed.
fn expansion_roots(db: &RoverDb, call: &RsMacroCall) -> Vec<SyntaxNode> {
    let call = PsiNode::new(call.clone());
    let Some(expansion) = RsPossibleMacroCallExt::expansion(&call, db) else {
        return Vec::new();
    };
    expansion
        .elements()
        .iter()
        .filter_map(|element| element.psi().try_syntax(db))
        .collect()
}

/// Whether `node` is the name of a call: the path of a called path expression or the name of a
/// method call.
fn is_call_site(node: &SyntaxNode) -> bool {
    match SyntaxKind::from_raw(node.kind()) {
        Some(SyntaxKind::METHOD_CALL) => true,
        Some(SyntaxKind::PATH) => node
            .parent()
            .filter(|parent| parent.kind() == SyntaxKind::PATH_EXPR.raw())
            .and_then(|path_expr| {
                let call = RsCallExpr::cast(path_expr.parent()?)?;
                Some(call.expr()?.syntax() == &path_expr)
            })
            .unwrap_or(false),
        _ => false,
    }
}

/// The function a call at `element` is made in: closures are part of the function they are
/// written in, and macro expansions part of the function of their macro call.
fn enclosing_function(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<PsiNode<RsFunction>> {
    element
        .contexts(db)
        .skip(1)
        .find(|node| AnyRsItemElement::can_cast(node.raw_kind()))?
        .cast::<RsFunction>()
}

/// The closure assigned to `binding` by `let binding = |..| ..;`.
fn closure_of_binding(db: &RoverDb, binding: &PsiNode<RsPatBinding>) -> Option<CallHierarchyItem> {
    let pat = binding.parent(db)?;
    if pat.kind() != SyntaxKind::PAT_IDENT {
        return None;
    }
    let let_decl = pat.parent(db)?.cast::<RsLetDecl>()?;
    let closure = RsLambdaExpr::cast(let_decl.syntax_node(db).expr()?.syntax().clone())?;
    Some(CallHierarchyItem::Closure(PsiNode::new(closure)))
}

/// How the call at `site` of `function` is dispatched: a method of a trait called by a path or
/// on a generic parameter, a trait object or an opaque type is chosen by the type the call is
/// made on.
fn dispatch_of(db: &RoverDb, function: &PsiNode<RsFunction>, site: &SyntaxNode) -> CallDispatch {
    if !matches!(function.owner(db), RsAbstractableOwner::Trait(_)) {
        return CallDispatch::Direct;
    }
    let receiver = RsMethodCall::cast(site.clone())
        .and_then(|call| RsDotExpr::cast(call.syntax().parent()?)?.expr());
    if let Some(receiver) = receiver {
        let self_ty = PsiNode::new(receiver).adjusted_type(db).strip_references();
        let is_concrete = !matches!(
            self_ty.kind(),
            TyKind::TypeParameter(_)
                | TyKind::TraitObject(_)
                | TyKind::Anon(_)
                | TyKind::Projection(_)
                | TyKind::Infer(_)
                | TyKind::FreshInfer(_)
                | TyKind::Placeholder(_)
                | TyKind::Unknown
        );
        if is_concrete {
            return CallDispatch::Direct;
        }
    }
    CallDispatch::Trait(function.clone())
}

/// The range in the source code of `range` of `node`: the range itself, or for macro
/// expansions the range of the macro argument it is expanded from, or else of the path of the
/// macro call.
fn source_range(db: &RoverDb, node: &SyntaxNode, range: TextRange) -> Option<FileRange> {
    let token = node.token_at_offset(range.start()).right_biased()?;
    let element = match token.find_navigation_target_if_macro_expansion(db) {
        Some(SyntaxElement::Token(source)) => {
            return Some(FileRange {
                file_id: source.file_id()?,
                range: source.text_range(),
            });
        }
        Some(SyntaxElement::Node(source)) => source,
        None => {
            return Some(FileRange {
                file_id: node.file_id()?,
                range,
            });
        }
    };
    Some(FileRange {
        file_id: element.file_id()?,
        range: element.text_range(),
    })
}

/// The token at `offset`, preferring names when the offset is between two tokens.
fn token_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    match root.token_at_offset(offset) {
        TokenAtOffset::None => None,
        TokenAtOffset::Single(token) => Some(token),
        TokenAtOffset::Between(left, right) => {
            if left.kind() == SyntaxKind::IDENTIFIER.raw()
                && right.kind() != SyntaxKind::IDENTIFIER.raw()
            {
                Some(left)
            } else {
                Some(right)
            }
        }
    }
}

fn is_name_of(token: &SyntaxToken, parent: &SyntaxNode) -> bool {
    token.kind() == SyntaxKind::IDENTIFIER.raw()
        && matches!(
            SyntaxKind::from_raw(parent.kind()),
            Some(SyntaxKind::FUNCTION | SyntaxKind::PAT_BINDING)
        )
}

/// Calls grouped by item and dispatch, in the order they are found.
#[derive(Default)]
struct Calls {
    calls: IndexMap<(CallHierarchyItem, CallDispatch), Vec<FileRange>>,
}

impl Calls {
    fn add(&mut self, item: CallHierarchyItem, dispatch: CallDispatch, range: FileRange) {
        let ranges = self.calls.entry((item, dispatch)).or_default();
        if !ranges.contains(&range) {
            ranges.push(range);
        }
    }

    fn finish(self) -> Vec<HierarchyCall> {
        self.calls
            .into_iter()
            .map(|((item, dispatch), ranges)| HierarchyCall {
                item,
                dispatch,
                ranges,
            })
            .collect()
    }
}
