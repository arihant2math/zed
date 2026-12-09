//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroHighlightingUtil.kt

use rover_db::RoverDb;
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::macros::macro_expansion::MacroExpansion;
use crate::psi::ext::{AnyRsPossibleMacroCall, CfgUtilsExt, RsPossibleMacroCallExt};

pub trait MacroHighlightingUtilExt {
    /// The macro call and its expansion, if the expansion should be highlighted: special
    /// macros (without a macro argument) and calls that don't exist after `cfg` evaluation are
    /// not highlighted. `ancestor_macro` is the macro call this call is expanded from.
    fn prepare_for_expansion_highlighting(
        &self,
        db: &RoverDb,
        ancestor_macro: Option<&MacroCallPreparedForHighlighting>,
    ) -> Option<MacroCallPreparedForHighlighting>;
}

impl MacroHighlightingUtilExt for AnyRsPossibleMacroCall {
    fn prepare_for_expansion_highlighting(
        &self,
        db: &RoverDb,
        ancestor_macro: Option<&MacroCallPreparedForHighlighting>,
    ) -> Option<MacroCallPreparedForHighlighting> {
        if let AnyRsPossibleMacroCall::MacroCall(call) = self
            && call.syntax_node(db).macro_argument().is_none()
        {
            // special macros should not be highlighted
            return None;
        }
        if !self.exists_after_expansion(db) {
            return None;
        }
        let expansion = self.expansion(db)?;
        let is_deeply_attr_macro = ancestor_macro.is_none_or(|it| it.is_deeply_attr_macro)
            && matches!(self, AnyRsPossibleMacroCall::MetaItem(_));
        Some(MacroCallPreparedForHighlighting {
            macro_call: self.clone(),
            expansion,
            is_deeply_attr_macro,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MacroCallPreparedForHighlighting {
    pub macro_call: AnyRsPossibleMacroCall,
    pub expansion: MacroExpansion,
    /// Whether the call and all the calls it is expanded from are attribute macro calls.
    pub is_deeply_attr_macro: bool,
}

impl MacroCallPreparedForHighlighting {
    /// The elements of the expansion to highlight; none if the expansion is not mapped to the
    /// call body.
    pub fn elements_for_highlighting(&self, db: &RoverDb) -> Vec<SyntaxElement> {
        if self.expansion.ranges(db).is_empty() {
            return Vec::new();
        }
        self.elements_for_error_highlighting(db)
    }

    /// All elements of the expansion file.
    pub fn elements_for_error_highlighting(&self, db: &RoverDb) -> Vec<SyntaxElement> {
        let root = self.expansion.file.psi_node().syntax(db);
        if root.text_range().is_empty() {
            return Vec::new();
        }
        let mut elements = Vec::new();
        collect_post_order(&root, &mut elements);
        elements.push(SyntaxElement::Node(root));
        elements
    }
}

/// Collects the descendants of `node`, children before their parents.
fn collect_post_order(node: &SyntaxNode, elements: &mut Vec<SyntaxElement>) {
    for child in node.children_with_tokens() {
        if let SyntaxElement::Node(child) = &child {
            collect_post_order(child, elements);
        }
        elements.push(child);
    }
}
