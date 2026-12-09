//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMacroCall.kt

use std::sync::Arc;

use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::stdext::HashCode;
use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsMacroCall};
use rover_syntax::literal::MacroBraces;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_set::TokenSet;
use smol_str::SmolStr;

use crate::crate_::CrateRef;
use crate::psi::element::{AnyRsElement, PsiNode, RsNode};
use crate::psi::ext::{AnyRsMacroDefinitionBase, RsModificationTrackerOwner};
use crate::psi::rs_file::RsFile;
use crate::stubs::stub_implementations::RsStubNode;

impl RsModificationTrackerOwner for PsiNode<RsMacroCall> {
    fn modification_tracker(&self, db: &RoverDb) -> Arc<AtomicModificationCounter> {
        todo!()
    }

    /// Increments the local counter; a change inside an `include!` call is a structure
    /// modification.
    fn inc_modification_count(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        todo!()
    }
}

/// The element types of macro call arguments.
const MACRO_ARGUMENT_TYPES: TokenSet = TokenSet::new(&[
    SyntaxKind::MACRO_ARGUMENT.raw(),
    SyntaxKind::FORMAT_MACRO_ARGUMENT.raw(),
    SyntaxKind::ASSERT_MACRO_ARGUMENT.raw(),
    SyntaxKind::EXPR_MACRO_ARGUMENT.raw(),
    SyntaxKind::VEC_MACRO_ARGUMENT.raw(),
    SyntaxKind::CONCAT_MACRO_ARGUMENT.raw(),
    SyntaxKind::ENV_MACRO_ARGUMENT.raw(),
    SyntaxKind::ASM_MACRO_ARGUMENT.raw(),
]);

pub trait RsMacroCallExt {
    /// The name of the called macro, empty if the path has no name.
    fn macro_name(&self, db: &RoverDb) -> SmolStr;

    /// Whether the call is an item of a module.
    fn is_top_level_expansion(&self, db: &RoverDb) -> bool;

    fn braces_kind(&self, db: &RoverDb) -> Option<MacroBraces>;

    /// The text of the macro argument without the braces.
    fn macro_body(&self, db: &RoverDb) -> Option<String>;

    /// The range of [`RsMacroCallExt::macro_body`] in the file.
    fn body_text_range(&self, db: &RoverDb) -> Option<TextRange>;

    /// The argument of the call, of one of the macro argument element types.
    fn macro_argument_element(&self, db: &RoverDb) -> Option<AnyRsElement>;

    /// The file an `include!` call includes.
    fn find_including_file(&self, db: &RoverDb) -> Option<RsFile>;

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode>;

    fn resolve_to_macro(&self, db: &RoverDb) -> Option<AnyRsMacroDefinitionBase>;

    /// The elements of the expansion, with nested macro calls replaced by their expansions.
    fn expansion_flatten(&self, db: &RoverDb) -> Vec<AnyRsElement>;

    /// Calls `processor` for the elements of the expansion, recursively expanding nested
    /// macro calls that exist after expansion, until it returns `true`.
    fn process_expansion_recursively(
        &self,
        db: &RoverDb,
        processor: &mut dyn FnMut(&AnyRsElement) -> bool,
    ) -> bool;

    /// Replaces an expression or statement macro call by `expr`.
    fn replace_with_expr(&self, db: &RoverDb, editor: &mut SyntaxEditor, expr: &PsiNode<RsExpr>);

    /// Whether the call is the `try!` macro of the standard library.
    fn is_std_try_macro(&self, db: &RoverDb) -> bool;

    /// Whether a language can be injected into the call: it has an argument.
    fn is_valid_host(&self, db: &RoverDb) -> bool;

    /// Replaces the call by a call parsed from `text`.
    fn update_text(&self, db: &RoverDb, editor: &mut SyntaxEditor, text: &str);
}

impl RsMacroCallExt for PsiNode<RsMacroCall> {
    fn macro_name(&self, db: &RoverDb) -> SmolStr {
        todo!()
    }

    fn is_top_level_expansion(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn braces_kind(&self, db: &RoverDb) -> Option<MacroBraces> {
        todo!()
    }

    fn macro_body(&self, db: &RoverDb) -> Option<String> {
        todo!()
    }

    fn body_text_range(&self, db: &RoverDb) -> Option<TextRange> {
        todo!()
    }

    fn macro_argument_element(&self, db: &RoverDb) -> Option<AnyRsElement> {
        todo!()
    }

    fn find_including_file(&self, db: &RoverDb) -> Option<RsFile> {
        todo!()
    }

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode> {
        todo!()
    }

    fn resolve_to_macro(&self, db: &RoverDb) -> Option<AnyRsMacroDefinitionBase> {
        todo!()
    }

    fn expansion_flatten(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        let mut list = Vec::new();
        self.process_expansion_recursively(db, &mut |it| {
            list.push(it.clone());
            false
        });
        list
    }

    fn process_expansion_recursively(
        &self,
        db: &RoverDb,
        processor: &mut dyn FnMut(&AnyRsElement) -> bool,
    ) -> bool {
        todo!()
    }

    fn replace_with_expr(&self, db: &RoverDb, editor: &mut SyntaxEditor, expr: &PsiNode<RsExpr>) {
        todo!()
    }

    fn is_std_try_macro(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_valid_host(&self, db: &RoverDb) -> bool {
        self.macro_argument_element(db).is_some()
    }

    fn update_text(&self, db: &RoverDb, editor: &mut SyntaxEditor, text: &str) {
        todo!()
    }
}

/// Calls `processor` for `element`, or for the expansion of `element` if it is a macro call
/// that exists after expansion.
fn process_recursively(
    db: &RoverDb,
    element: &AnyRsElement,
    processor: &mut dyn FnMut(&AnyRsElement) -> bool,
) -> bool {
    todo!()
}

pub trait RsMacroCallRsExprExt {
    /// The string value of a string literal or of a `concat!` or `env!` call of string
    /// literals.
    fn value(&self, db: &RoverDb) -> Option<String>;
}

impl RsMacroCallRsExprExt for PsiNode<RsExpr> {
    fn value(&self, db: &RoverDb) -> Option<String> {
        get_value(db, self, None)
    }
}

/// The value of `expr`. `crate_or_null` is passed to avoid triggering resolve.
fn get_value(
    db: &RoverDb,
    expr: &PsiNode<RsExpr>,
    crate_or_null: Option<&CrateRef>,
) -> Option<String> {
    todo!()
}

pub trait RsMacroCallRsStubNodeExt {
    /// The path an `include!` call stub includes. `crate_` is passed to avoid triggering
    /// resolve.
    fn get_include_macro_argument(&self, db: &RoverDb, crate_: &CrateRef) -> Option<String>;
}

impl RsMacroCallRsStubNodeExt for RsStubNode<'_> {
    fn get_include_macro_argument(&self, db: &RoverDb, crate_: &CrateRef) -> Option<String> {
        todo!()
    }
}
