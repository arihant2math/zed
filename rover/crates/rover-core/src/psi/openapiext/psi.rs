//! Ported from intellij-rust: src/main/kotlin/org/rust/openapiext/psi.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{self, RsMacroCall, RsMetaItem};

use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;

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
    todo!()
}

#[allow(dead_code)]
struct RsWithMacrosRecursiveElementWalkingVisitor<'a> {
    db: &'a RoverDb,
    processor: &'a mut dyn PsiTreeProcessor,
    result: bool,
}

#[allow(dead_code)]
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

    fn visit_element(&mut self, element: &PsiNode<RsNode>) {
        todo!()
    }

    fn should_expand_macro(&self, element: &PsiNode<RsMacroCall>) -> bool {
        todo!()
    }

    fn process_macro<N: nodes::RsPossibleMacroCall>(
        &mut self,
        element: &PsiNode<N>,
        path: Option<PsiNode<RsNode>>,
    ) {
        todo!()
    }

    fn try_process_attr_proc_macro(
        &mut self,
        proc_macro_attribute: Option<&ProcMacroAttribute<PsiNode<RsMetaItem>>>,
    ) -> bool {
        todo!()
    }

    fn try_process_derive_proc_macro(
        &mut self,
        proc_macro_attribute: Option<&ProcMacroAttribute<PsiNode<RsMetaItem>>>,
    ) {
        todo!()
    }
}
