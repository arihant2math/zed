//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroExpansion.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsMacroCall, RsPat, RsTypeReference};

pub use rover_syntax::parser::MacroExpansionContext;

use crate::macros::errors::MacroExpansionAndParsingError;
use crate::macros::macro_expander::MacroExpander;
use crate::macros::range_map::RangeMap;
use crate::macros::rs_expanded_element::AnyRsExpandedElement;
use crate::macros::rs_macro_data_with_hash::RsMacroDataWithHash;
use crate::psi::element::PsiNode;
use crate::psi::ext::AnyRsPossibleMacroCall;
use crate::psi::rs_file::RsFile;
use crate::psi::rs_psi_factory::RsPsiFactory;

pub trait MacroExpansionRsMacroCallExt {
    /// The syntactic context the macro call is expanded in, determined by its parent.
    fn expansion_context(&self, db: &RoverDb) -> MacroExpansionContext;

    fn is_expr_or_stmt_context(&self, db: &RoverDb) -> bool;
}

impl MacroExpansionRsMacroCallExt for PsiNode<RsMacroCall> {
    fn expansion_context(&self, db: &RoverDb) -> MacroExpansionContext {
        todo!()
    }

    fn is_expr_or_stmt_context(&self, db: &RoverDb) -> bool {
        matches!(
            self.expansion_context(db),
            MacroExpansionContext::Expr | MacroExpansionContext::Stmt
        )
    }
}

pub trait MacroExpansionRsPossibleMacroCallExt {
    /// The syntactic context the macro call is expanded in. Attribute and derive macros are
    /// always expanded to items.
    fn expansion_context(&self, db: &RoverDb) -> MacroExpansionContext;
}

impl MacroExpansionRsPossibleMacroCallExt for AnyRsPossibleMacroCall {
    fn expansion_context(&self, db: &RoverDb) -> MacroExpansionContext {
        todo!()
    }
}

/// The result of a macro expansion: the expanded elements in the file they were parsed into.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MacroExpansion {
    pub file: RsFile,
    pub kind: MacroExpansionKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MacroExpansionKind {
    Expr {
        expr: PsiNode<RsExpr>,
    },
    Pat {
        pat: PsiNode<RsPat>,
    },
    Type {
        type_: PsiNode<RsTypeReference>,
    },
    MetaItemValue {
        value: AnyRsExpandedElement,
    },
    /// Can contain items, macros and macro calls.
    Items {
        elements: Vec<AnyRsExpandedElement>,
    },
    /// Can contain items, statements and a tail expression.
    Stmts {
        elements: Vec<AnyRsExpandedElement>,
    },
}

impl MacroExpansion {
    pub fn new(file: RsFile, kind: MacroExpansionKind) -> MacroExpansion {
        MacroExpansion { file, kind }
    }

    /// The expanded elements. Can be empty.
    pub fn elements(&self) -> Vec<AnyRsExpandedElement> {
        match &self.kind {
            MacroExpansionKind::Expr { expr } => vec![expr.clone().into()],
            MacroExpansionKind::Pat { pat } => vec![pat.clone().into()],
            MacroExpansionKind::Type { type_ } => vec![type_.clone().into()],
            MacroExpansionKind::MetaItemValue { value } => vec![value.clone()],
            MacroExpansionKind::Items { elements } | MacroExpansionKind::Stmts { elements } => {
                elements.clone()
            }
        }
    }

    /// The mapping of the ranges of the expansion to the body of the macro call. Expansion
    /// files store it as an attribute, in-memory expansions keep it in their user data.
    pub fn ranges(&self, db: &RoverDb) -> Arc<RangeMap> {
        todo!()
    }
}

/// Parses `expanded_text` in `context` and extracts the expanded elements.
pub fn parse_expanded_text_with_context(
    db: &RoverDb,
    context: MacroExpansionContext,
    factory: &RsPsiFactory,
    expanded_text: &str,
) -> Option<MacroExpansion> {
    todo!()
}

/// Extracts the expanded elements from `expanded_file`, the file a call was previously expanded
/// to in `context`.
pub fn get_expansion_from_expanded_file(
    db: &RoverDb,
    context: MacroExpansionContext,
    expanded_file: &RsFile,
) -> Option<MacroExpansion> {
    todo!()
}

pub trait MacroExpansionMacroExpanderExt<T, E>: MacroExpander<T, E> {
    /// Expands `call` with the macro `def` and parses the expansion. With `use_cache`, the
    /// expansion is taken from (and stored to) the macro expansion cache, and item expansions
    /// get their stubs from it too. With `store_range_map`, the range map of the expansion is
    /// kept with the expansion file.
    fn expand_macro(
        &self,
        db: &RoverDb,
        def: &RsMacroDataWithHash<T>,
        call: &AnyRsPossibleMacroCall,
        store_range_map: bool,
        use_cache: bool,
    ) -> Result<MacroExpansion, MacroExpansionAndParsingError<E>> {
        todo!()
    }
}

impl<T, E, M: MacroExpander<T, E> + ?Sized> MacroExpansionMacroExpanderExt<T, E> for M {}
