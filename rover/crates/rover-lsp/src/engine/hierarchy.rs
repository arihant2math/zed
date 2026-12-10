//! Call hierarchy: the items at a position and their incoming and outgoing calls.

use rover_core::presentation::get_presentation;
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode};
use rover_core::psi::ext::{RsAbstractableExt, RsAbstractableOwner};
use rover_db::RoverDb;
use rover_ide::framework::{FilePosition, NavigationTarget};
use rover_ide::hierarchy::{
    CallDispatch, CallHierarchyItem, HierarchyCall, call_hierarchy_items, incoming_calls,
    outgoing_calls,
};
use rover_syntax::generated::nodes::RsFunction;

use crate::engine::analysis::{navigation_target, rust_root};
use crate::handlers::{CallDispatchKind, CallHierarchyCall};

/// The functions and closures declared or called at `position`.
pub fn targets(db: &RoverDb, position: FilePosition) -> Vec<NavigationTarget> {
    call_hierarchy_items(db, position)
        .iter()
        .filter_map(|item| {
            let mut target = item_target(db, item)?;
            target.description = target.container_name.as_ref().map(ToString::to_string);
            Some(target)
        })
        .collect()
}

pub fn incoming(db: &RoverDb, position: FilePosition) -> Vec<CallHierarchyCall> {
    item_at(db, position)
        .map(|item| hierarchy_calls(db, incoming_calls(db, &item), Side::Caller))
        .unwrap_or_default()
}

pub fn outgoing(db: &RoverDb, position: FilePosition) -> Vec<CallHierarchyCall> {
    item_at(db, position)
        .map(|item| hierarchy_calls(db, outgoing_calls(db, &item), Side::Callee(position)))
        .unwrap_or_default()
}

/// The item of a call hierarchy request: the one declared at `position`.
fn item_at(db: &RoverDb, position: FilePosition) -> Option<CallHierarchyItem> {
    rust_root(db, position.file_id)?;
    call_hierarchy_items(db, position).into_iter().next()
}

/// Which end of the calls the items are: the ranges of the calls are in the file of the caller.
#[derive(Clone, Copy)]
enum Side {
    Caller,
    /// The callees of the item at the position.
    Callee(FilePosition),
}

fn hierarchy_calls(db: &RoverDb, calls: Vec<HierarchyCall>, side: Side) -> Vec<CallHierarchyCall> {
    calls
        .into_iter()
        .filter_map(|call| {
            let mut target = item_target(db, &call.item)?;
            let ranges_file = match side {
                Side::Caller => target.file_id,
                Side::Callee(position) => position.file_id,
            };
            let ranges = call
                .ranges
                .iter()
                .filter(|range| range.file_id == ranges_file)
                .map(|range| range.range)
                .collect();
            target.description =
                Some(describe(db, &target, &call.dispatch)).filter(|it| !it.is_empty());
            let dispatch = match call.dispatch {
                CallDispatch::Direct => CallDispatchKind::Direct,
                CallDispatch::Trait(_) => CallDispatchKind::Trait,
                CallDispatch::Implementation(_) => CallDispatchKind::Implementation,
            };
            Some(CallHierarchyCall {
                target,
                ranges,
                dispatch,
            })
        })
        .collect()
}

/// The detail of a call: where the caller or callee is, and how the calls reach the function.
fn describe(db: &RoverDb, target: &NavigationTarget, dispatch: &CallDispatch) -> String {
    let via = match dispatch {
        CallDispatch::Direct => None,
        CallDispatch::Trait(method) => {
            Some(format!("via trait `{}`", trait_method_name(db, method)))
        }
        CallDispatch::Implementation(method) => {
            let location = get_presentation(db, method).location_string;
            Some(match location {
                Some(location) => format!("calls `{location}`"),
                None => "calls an implementation".to_owned(),
            })
        }
    };
    [target.container_name.as_ref().map(ToString::to_string), via]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// `Trait::method` for a method of a trait.
fn trait_method_name(db: &RoverDb, method: &PsiNode<RsFunction>) -> String {
    let name = CallHierarchyItem::Function(method.clone()).name(db);
    let trait_name = match method.owner(db) {
        RsAbstractableOwner::Trait(trait_) => trait_
            .syntax_node(db)
            .identifier()
            .map(|identifier| identifier.text().to_owned()),
        _ => None,
    };
    match trait_name {
        Some(trait_name) => format!("{trait_name}::{name}"),
        None => name.to_string(),
    }
}

fn item_target(db: &RoverDb, item: &CallHierarchyItem) -> Option<NavigationTarget> {
    let element = item.element();
    match item {
        CallHierarchyItem::Function(_) => navigation_target(db, &element),
        CallHierarchyItem::Closure(closure) => {
            let psi = closure.psi();
            let mut target = NavigationTarget::new(psi.file_id()?, psi.text_range(), item.name(db));
            target.focus_range = item.focus_token(db).map(|token| token.text_range());
            target.container_name = psi
                .ancestor_strict::<PsiNode<RsFunction>>(db)
                .and_then(|function| navigation_target(db, &AnyRsElement::Function(function)))
                .map(|function| function.name);
            target.element = Some(element.node_key());
            Some(target)
        }
    }
}
