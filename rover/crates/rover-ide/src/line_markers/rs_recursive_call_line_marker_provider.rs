//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/RsRecursiveCallLineMarkerProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::icons::{RsIcon, RsIcons};
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::RsReferenceElement;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsCallExpr, RsFunction, RsMethodCall, RsPath, RsPathExpr};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rustc_hash::FxHashSet;

use crate::framework::GutterIconAlignment;
use crate::line_markers::{RsLineMarkerInfo, RsLineMarkerInfoUtils};

/// Line marker provider that annotates recursive function and method calls with
/// an icon on the gutter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsRecursiveCallLineMarkerProvider;

impl RsRecursiveCallLineMarkerProvider {
    pub fn name(&self) -> String {
        RsBundle::message("gutter.rust.recursive.call.name", &[])
    }

    pub fn icon(&self) -> RsIcon {
        RsIcons::RECURSIVE_CALL
    }

    pub fn get_line_marker_info(
        &self,
        _db: &RoverDb,
        _element: &SyntaxElement,
    ) -> Option<RsLineMarkerInfo> {
        None
    }

    /// At most one marker per line.
    pub fn collect_slow_line_markers(
        &self,
        db: &RoverDb,
        elements: &[SyntaxElement],
    ) -> Vec<RsLineMarkerInfo> {
        let mut lines = FxHashSet::default();
        let mut result = Vec::new();

        for el in elements {
            if !is_recursive_call_identifier(db, el) {
                continue;
            }
            let Some(line_index) = el.file_id().and_then(|file_id| db.line_index(file_id)) else {
                continue;
            };
            let Some(line_col) = line_index.line_col(el.text_range().start()) else {
                continue;
            };
            if lines.insert(line_col.line) {
                result.push(RsLineMarkerInfoUtils::create(
                    el.text_range(),
                    self.icon(),
                    None,
                    GutterIconAlignment::Right,
                    || RsBundle::message("gutter.rust.recursive.call.name", &[]),
                ));
            }
        }
        result
    }
}

fn is_recursive_call_identifier(db: &RoverDb, el: &SyntaxElement) -> bool {
    let Some(parent) = el.parent() else {
        return false;
    };
    let is_identifier_of = |identifier: Option<SyntaxToken>| matches!(el, SyntaxElement::Token(token) if Some(token) == identifier.as_ref());

    if let Some(method_call) = RsMethodCall::cast(parent.clone())
        && is_identifier_of(method_call.identifier())
        && PsiNode::new(method_call)
            .reference(db)
            .is_some_and(|reference| is_recursive(db, &*reference))
    {
        return true;
    }
    let Some(path) = RsPath::cast(parent) else {
        return false;
    };
    if !is_identifier_of(path.identifier()) {
        return false;
    }
    let call_callee = path
        .syntax()
        .parent()
        .and_then(RsPathExpr::cast)
        .filter(|expr| {
            expr.syntax()
                .parent()
                .and_then(RsCallExpr::cast)
                .and_then(|call| call.expr())
                .is_some_and(|callee| callee.syntax() == expr.syntax())
        });
    call_callee.is_some()
        && PsiNode::new(path)
            .reference(db)
            .is_some_and(|reference| is_recursive(db, &*reference))
}

/// Whether the reference resolves to the function it is contained in.
fn is_recursive(db: &RoverDb, reference: &dyn RsReference) -> bool {
    let Some(def) = reference.resolve(db) else {
        return false;
    };
    reference
        .element()
        .ancestor_strict::<PsiNode<RsFunction>>(db)
        .is_some_and(|function| function.node_key() == def.node_key())
}
