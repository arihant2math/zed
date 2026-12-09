//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/psi.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMacroCall, RsMetaItem};
use rover_syntax::red::TreeOrigin;

use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{
    AnyRsAttrProcMacroOwner, RsAttrProcMacroOwner, RsMacroCallExt, RsPossibleMacroCall,
    RsPossibleMacroCallExt,
};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;
use crate::psi::rs_code_fragment::RsCodeFragment;

/// Iterates all children of `element` and invokes `action` for each one.
pub fn for_each_child(
    db: &RoverDb,
    element: &impl PsiElement,
    mut action: impl FnMut(PsiNode<RsNode>),
) {
    for child in element.children_of_type::<PsiNode<RsNode>>(db) {
        action(child);
    }
}

/// Behaves like `PsiTreeUtil.findChildrenOfAnyType`, but also collects elements expanded from macros.
///
/// `T` stands for the set of classes to collect, e.g. an `AnyRs*` enum.
pub fn find_descendants_with_macros_of_any_type<T: FromPsiNode>(
    db: &RoverDb,
    element: Option<&PsiNode<RsNode>>,
    strict: bool,
) -> Vec<T> {
    let Some(element) = element else {
        return Vec::new();
    };
    let mut result = Vec::new();
    process_elements_with_macros_psi_element_processor(db, element, |each| {
        if strict && each == element {
            return true;
        }
        if let Some(found) = T::from_psi_node(each.clone()) {
            result.push(found);
        }
        true
    });
    result
}

pub trait PsiTreeProcessor {
    fn execute(&mut self, element: &PsiNode<RsNode>) -> TreeStatus;
}

impl<F: FnMut(&PsiNode<RsNode>) -> TreeStatus> PsiTreeProcessor for F {
    fn execute(&mut self, element: &PsiNode<RsNode>) -> TreeStatus {
        self(element)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TreeStatus {
    VisitChildren,
    SkipChildren,
    Abort,
}

/// Like [`process_elements_with_macros`], for a processor that returns `false` to stop the walk.
pub fn process_elements_with_macros_psi_element_processor(
    db: &RoverDb,
    element: &impl PsiElement,
    mut processor: impl FnMut(&PsiNode<RsNode>) -> bool,
) -> bool {
    process_elements_with_macros(db, element, |it: &PsiNode<RsNode>| {
        if processor(it) {
            TreeStatus::VisitChildren
        } else {
            TreeStatus::Abort
        }
    })
}

/// Behaves like `PsiTreeUtil.processElements`, but also visits elements expanded from macros.
///
/// Returns `false` if the walk was aborted by the processor.
pub fn process_elements_with_macros(
    db: &RoverDb,
    element: &impl PsiElement,
    mut processor: impl PsiTreeProcessor,
) -> bool {
    process_elements_with_macros_dyn(db, &element.psi(), &mut processor)
}

fn process_elements_with_macros_dyn(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    processor: &mut dyn PsiTreeProcessor,
) -> bool {
    if !is_physical(db, element) {
        match processor.execute(element) {
            TreeStatus::VisitChildren => {}
            TreeStatus::SkipChildren => return true,
            TreeStatus::Abort => return false,
        }
        for child in children(db, element) {
            let expandable_call = child
                .cast::<RsMacroCall>()
                .filter(|call| has_macro_argument(db, call));
            match expandable_call {
                Some(call) => {
                    let Some(expansion) = call.expansion(db) else {
                        continue;
                    };
                    for expanded in expansion.elements() {
                        if !process_elements_with_macros_dyn(db, &expanded.psi(), processor) {
                            return false;
                        }
                    }
                }
                None => {
                    if !process_elements_with_macros_dyn(db, &child, processor) {
                        return false;
                    }
                }
            }
        }
        return true;
    }

    let mut visitor = RsWithMacrosRecursiveElementWalkingVisitor::new(db, processor);
    visitor.visit_element(element);
    visitor.result
}

/// Whether the tree of `element` is a real tree rather than an in-memory copy, such as a
/// completion copy of a file or a synthetic tree.
fn is_physical(db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
    if element.tree_id().is_physical() {
        return true;
    }
    let root = element.syntax(db).root();
    match root.origin() {
        TreeOrigin::Physical(_)
        | TreeOrigin::MacroExpansion { .. }
        | TreeOrigin::Doctest { .. } => true,
        TreeOrigin::CodeFragment { .. } => {
            RsCodeFragment::from_root(&root).is_none_or(|fragment| fragment.is_physical())
        }
        TreeOrigin::Synthetic { .. } => false,
    }
}

fn children(db: &RoverDb, element: &PsiNode<RsNode>) -> ChildrenIter {
    Box::new(
        element
            .syntax(db)
            .children()
            .map(|child| PsiNode::new(RsNode::from(child))),
    )
}

type ChildrenIter = Box<dyn Iterator<Item = PsiNode<RsNode>>>;

fn has_macro_argument(db: &RoverDb, call: &PsiNode<RsMacroCall>) -> bool {
    call.syntax_node(db).macro_argument().is_some()
}

struct RsWithMacrosRecursiveElementWalkingVisitor<'a> {
    db: &'a RoverDb,
    processor: &'a mut dyn PsiTreeProcessor,
    result: bool,
}

impl<'a> RsWithMacrosRecursiveElementWalkingVisitor<'a> {
    fn new(
        db: &'a RoverDb,
        processor: &'a mut dyn PsiTreeProcessor,
    ) -> RsWithMacrosRecursiveElementWalkingVisitor<'a> {
        RsWithMacrosRecursiveElementWalkingVisitor {
            db,
            processor,
            result: true,
        }
    }

    /// Visits `element` and its descendants. The walk is stopped by an abort of the processor,
    /// which also makes [`Self::result`] `false`.
    fn visit_element(&mut self, element: &PsiNode<RsNode>) {
        self.visit(element, false);
    }

    /// Returns whether the children of `element` have to be walked by the caller, which is only
    /// the case for descendants of the element the walk started from (`in_walk`).
    fn visit(&mut self, element: &PsiNode<RsNode>, in_walk: bool) -> bool {
        let proc_macro_attribute = AnyRsAttrProcMacroOwner::from_psi_node(element.clone())
            .and_then(|owner| owner.proc_macro_attribute_with_derives(self.db));
        if self.try_process_attr_proc_macro(proc_macro_attribute.as_ref()) {
            return false;
        }

        match self.processor.execute(element) {
            TreeStatus::VisitChildren => {
                let mut walk_children = false;
                let macro_call = element
                    .cast::<RsMacroCall>()
                    .filter(|call| self.should_expand_macro(call));
                if let Some(call) = macro_call {
                    let path = call.path(self.db).map(|path| path.upcast());
                    self.process_macro(&call, path);
                } else if in_walk {
                    walk_children = true;
                } else {
                    self.walk_children(element);
                }
                self.try_process_derive_proc_macro(proc_macro_attribute.as_ref());
                walk_children
            }
            TreeStatus::SkipChildren => false,
            TreeStatus::Abort => {
                self.result = false;
                false
            }
        }
    }

    fn walk_children(&mut self, root: &PsiNode<RsNode>) {
        let mut stack = vec![children(self.db, root)];
        while self.result {
            let Some(siblings) = stack.last_mut() else {
                break;
            };
            match siblings.next() {
                Some(element) => {
                    if self.visit(&element, true) {
                        stack.push(children(self.db, &element));
                    }
                }
                None => {
                    stack.pop();
                }
            }
        }
    }

    fn should_expand_macro(&self, element: &PsiNode<RsMacroCall>) -> bool {
        let syntax = element.syntax_node(self.db);
        let is_write_macro = syntax.format_macro_argument().is_some() && {
            let name = element.macro_name(self.db);
            name == "write" || name == "writeln"
        };
        syntax.macro_argument().is_some() || is_write_macro
    }

    fn process_macro(&mut self, element: &impl RsPossibleMacroCall, path: Option<PsiNode<RsNode>>) {
        if let Some(path) = path {
            self.visit_element(&path);
        }
        if !self.result {
            return;
        }

        let Some(expansion) = element.expansion(self.db) else {
            return;
        };
        for expanded_element in expansion.elements() {
            self.visit_element(&expanded_element.psi());
            if !self.result {
                return;
            }
        }
    }

    fn try_process_attr_proc_macro(
        &mut self,
        proc_macro_attribute: Option<&ProcMacroAttribute<PsiNode<RsMetaItem>>>,
    ) -> bool {
        let Some(ProcMacroAttribute::Attr { attr, .. }) = proc_macro_attribute else {
            return false;
        };
        let path = attr.path(self.db).map(|path| path.upcast());
        self.process_macro(attr, path);
        true
    }

    fn try_process_derive_proc_macro(
        &mut self,
        proc_macro_attribute: Option<&ProcMacroAttribute<PsiNode<RsMetaItem>>>,
    ) {
        let Some(ProcMacroAttribute::Derive { derives }) = proc_macro_attribute else {
            return;
        };
        for derive in derives {
            if !self.result {
                return;
            }
            self.process_macro(derive, None);
        }
    }
}
