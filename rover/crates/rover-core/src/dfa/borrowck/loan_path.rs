//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/borrowck/LoanPath.kt

use std::hash::{Hash, Hasher};

use smol_str::SmolStr;

use crate::dfa;
use crate::dfa::borrowck::BorrowCheckContext;
use crate::dfa::{Categorization, Cmt, MutabilityCategory, PointerKind};
use crate::psi::element::AnyRsElement;
use crate::types::regions::Scope;
use crate::types::ty::Ty;

/// A path to a memory location that can be moved out of or assigned to, e.g. `a.b.c`.
///
/// Equality and hashing only consider [`LoanPath::kind`].
#[derive(Debug, Clone)]
pub struct LoanPath {
    pub kind: LoanPathKind,
    pub ty: Ty,
    pub element: AnyRsElement,
}

impl LoanPath {
    pub fn new(kind: LoanPathKind, ty: Ty, element: AnyRsElement) -> LoanPath {
        LoanPath { kind, ty, element }
    }

    pub fn kill_scope(&self, bccx: &BorrowCheckContext<'_>) -> Scope {
        match &self.kind {
            LoanPathKind::Var { declaration } => match declaration {
                AnyRsElement::PatBinding(variable) => bccx
                    .cfg
                    .region_scope_tree
                    .get_variable_scope_rs_pat_binding(variable)
                    .unwrap_or_else(|| Scope::Node(declaration.clone())),
                _ => Scope::Node(declaration.clone()),
            },
            LoanPathKind::Downcast { loan_path, .. } | LoanPathKind::Extend { loan_path, .. } => {
                loan_path.kill_scope(bccx)
            }
        }
    }

    pub fn compute_for(cmt: &Cmt) -> Option<LoanPath> {
        let loan_path = |kind| LoanPath::new(kind, cmt.ty.clone(), cmt.element.clone());

        match cmt.category.as_ref()? {
            Categorization::Rvalue { .. } | Categorization::StaticItem => None,

            Categorization::Local { declaration } => Some(loan_path(LoanPathKind::Var {
                declaration: declaration.clone(),
            })),

            Categorization::Deref {
                cmt: base_cmt,
                pointer_kind,
            } => {
                let base_lp = LoanPath::compute_for(base_cmt)?;
                Some(loan_path(LoanPathKind::Extend {
                    loan_path: Box::new(base_lp),
                    mut_category: cmt.mutability_category,
                    lp_element: LoanPathElement::Deref {
                        kind: pointer_kind.clone(),
                    },
                }))
            }

            Categorization::Interior(category) => {
                let base_cmt = &category.cmt;
                let base_lp = LoanPath::compute_for(base_cmt)?;
                let interior_element = match &base_cmt.category {
                    Some(Categorization::Downcast { element, .. }) => Some(element.clone()),
                    _ => None,
                };
                let lp_element =
                    LoanPathElement::Interior(Interior::from_category(category, interior_element));
                Some(loan_path(LoanPathKind::Extend {
                    loan_path: Box::new(base_lp),
                    mut_category: cmt.mutability_category,
                    lp_element,
                }))
            }

            Categorization::Downcast {
                cmt: base_cmt,
                element,
            } => {
                let base_lp = LoanPath::compute_for(base_cmt)?;
                Some(loan_path(LoanPathKind::Downcast {
                    loan_path: Box::new(base_lp),
                    element: element.clone(),
                }))
            }
        }
    }
}

impl PartialEq for LoanPath {
    fn eq(&self, other: &LoanPath) -> bool {
        self.kind == other.kind
    }
}

impl Eq for LoanPath {}

impl Hash for LoanPath {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.kind.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LoanPathKind {
    /// Relates to the `Local` memory category.
    Var { declaration: AnyRsElement },
    /// Relates to the `Downcast` memory category.
    Downcast {
        loan_path: Box<LoanPath>,
        element: AnyRsElement,
    },
    /// Relates to the `Deref` and `Interior` memory categories.
    Extend {
        loan_path: Box<LoanPath>,
        mut_category: MutabilityCategory,
        lp_element: LoanPathElement,
    },
}

impl LoanPathKind {
    /// The loan path this one extends, if any.
    pub fn base_loan_path(&self) -> Option<&LoanPath> {
        match self {
            LoanPathKind::Var { .. } => None,
            LoanPathKind::Downcast { loan_path, .. } | LoanPathKind::Extend { loan_path, .. } => {
                Some(loan_path)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LoanPathElement {
    Deref { kind: PointerKind },
    Interior(Interior),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Interior {
    pub element: Option<AnyRsElement>,
    pub kind: InteriorKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum InteriorKind {
    Field { name: Option<SmolStr> },
    Index,
    Pattern(dfa::SlicePosition),
}

impl Interior {
    pub fn from_category(category: &dfa::Interior, element: Option<AnyRsElement>) -> Interior {
        let kind = match &category.kind {
            dfa::InteriorKind::Field { name } => InteriorKind::Field { name: name.clone() },
            dfa::InteriorKind::Index => InteriorKind::Index,
            dfa::InteriorKind::Pattern(position) => InteriorKind::Pattern(*position),
        };
        Interior { element, kind }
    }
}
