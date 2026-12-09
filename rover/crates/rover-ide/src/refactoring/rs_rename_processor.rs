//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsRenameProcessor.kt

use std::fmt;
use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::icons::RsIcon;
use rover_base::text::TextRange;
use rover_base::vfs::VfsPath;
use rover_core::psi::element::{AnyRsElement, AnyRsNamedElement, PsiElement, PsiNode, RsNode};
use rover_core::psi::rs_psi_impl_util::SearchScope;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::framework::editor::Editor;
use crate::framework::refactoring::RefactoringConflict;

/// An element renamed by a rename refactoring: a Rust element (files included), a directory,
/// or the name in a macro call an element was expanded from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RenameTarget {
    Element(AnyRsElement),
    Directory(VfsPath),
    FakeMacroExpansion(RsFakeMacroExpansionRenameablePsiElement),
}

/// The elements renamed together by a rename refactoring with their new names, in the order
/// they were added.
pub type AllRenames = IndexMap<RenameTarget, String>;

/// A usage of a renamed element, IntelliJ's `UsageInfo`.
#[derive(Clone)]
pub struct UsageInfo {
    /// The element containing the usage, `None` if it is gone.
    pub element: Option<AnyRsElement>,
    /// The range of the usage relative to the start of `element`.
    pub range_in_element: Option<TextRange>,
    pub reference: Option<Arc<dyn RsReference>>,
    /// Whether the usage is an occurrence in a comment, a string or a non-code file.
    pub is_non_code_usage: bool,
}

impl UsageInfo {
    pub fn from_reference(db: &RoverDb, reference: Arc<dyn RsReference>) -> UsageInfo {
        UsageInfo {
            element: Some(reference.element()),
            range_in_element: Some(reference.range_in_element(db)),
            reference: Some(reference),
            is_non_code_usage: false,
        }
    }
}

impl fmt::Debug for UsageInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UsageInfo")
            .field("element", &self.element)
            .field("range_in_element", &self.range_in_element)
            .field("has_reference", &self.reference.is_some())
            .field("is_non_code_usage", &self.is_non_code_usage)
            .finish()
    }
}

/// Renames Rust named elements: keeps struct literal shorthands and field patterns valid,
/// quotes lifetimes and labels, renames trait member implementations and the directories
/// owned by modules along with them, and renames names in macro calls that elements were
/// expanded from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsRenameProcessor;

impl RsRenameProcessor {
    /// The name of `element` in the rename dialog, `module <name>` for module files. `None`
    /// for the default name.
    pub fn full_name(&self, db: &RoverDb, element: &RenameTarget) -> Option<String> {
        todo!()
    }

    pub fn can_process_element(&self, element: &RenameTarget) -> bool {
        match element {
            RenameTarget::Element(element) => AnyRsNamedElement::can_cast(element.raw_kind()),
            RenameTarget::FakeMacroExpansion(_) => true,
            RenameTarget::Directory(_) => false,
        }
    }

    /// Reports the local variables, parameters and bindings of the enclosing function that
    /// renaming the binding `element` to `new_name` would clash with.
    pub fn find_existing_name_conflicts(
        &self,
        db: &RoverDb,
        element: &RenameTarget,
        new_name: &str,
        conflicts: &mut Vec<RefactoringConflict>,
    ) {
        todo!()
    }

    /// Renames `element` and its `usages` to `new_name`, expanding struct literal field
    /// shorthands and binding field patterns that would otherwise change their meaning.
    pub fn rename_element(
        &self,
        db: &RoverDb,
        transaction: &mut PsiTransaction,
        element: &RenameTarget,
        new_name: &str,
        usages: &[UsageInfo],
    ) -> Result<(), PsiTransactionError> {
        todo!()
    }

    /// Records the new name of `element`: quoted for lifetimes and labels, unquoted otherwise.
    pub fn prepare_renaming_with_scope(
        &self,
        db: &RoverDb,
        element: &RenameTarget,
        new_name: &str,
        all_renames: &mut AllRenames,
        scope: &SearchScope,
    ) {
        todo!()
    }

    /// The element to rename when the user renames `element`: the trait item an impl member
    /// implements, or the name in a macro call the element was expanded from.
    pub fn substitute_element_to_rename(
        &self,
        db: &RoverDb,
        element: &RenameTarget,
        editor: Option<&Editor>,
    ) -> RenameTarget {
        todo!()
    }

    /// The references to `element` (to the expanded element for names in macro calls) in
    /// `search_scope`.
    pub fn find_references(
        &self,
        db: &RoverDb,
        element: &RenameTarget,
        search_scope: &SearchScope,
        search_in_comments_and_strings: bool,
    ) -> Vec<Arc<dyn RsReference>> {
        todo!()
    }

    /// Collects in `all_renames` the elements renamed together with `element`: the
    /// implementations of a trait member and the directory owned by a module.
    pub fn prepare_renaming(
        &self,
        db: &RoverDb,
        element: &RenameTarget,
        new_name: &str,
        all_renames: &mut AllRenames,
    ) {
        todo!()
    }

    fn find_fake_element_for_rename_in_macro_body(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
    ) -> Option<RsFakeMacroExpansionRenameablePsiElement> {
        todo!()
    }
}

fn ensure_quote(name: &str) -> String {
    if name.starts_with('\'') {
        name.to_owned()
    } else {
        format!("'{name}")
    }
}

/// A name in the source of a macro call standing for the element `expanded_element` expanded
/// from it, so that renaming the name renames the element.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsFakeMacroExpansionRenameablePsiElement {
    pub expanded_element: AnyRsNamedElement,
    pub kind: RsFakeMacroExpansionRenameablePsiElementKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsFakeMacroExpansionRenameablePsiElementKind {
    /// The element is the expansion of `source_element`, the input of an attribute macro.
    AttrMacro { source_element: AnyRsNamedElement },
    /// The name comes from `source_element`, an `RsMacroBodyIdent` or `RsMacroBodyQuoteIdent`
    /// of a `macro_rules!` body.
    BangMacro { source_element: AnyRsElement },
    /// The name comes from the identifier `source_element` of a path in an attribute macro
    /// input.
    AttrPath { source_element: SyntaxToken },
}

impl RsFakeMacroExpansionRenameablePsiElement {
    pub fn new(
        expanded_element: AnyRsNamedElement,
        kind: RsFakeMacroExpansionRenameablePsiElementKind,
    ) -> RsFakeMacroExpansionRenameablePsiElement {
        RsFakeMacroExpansionRenameablePsiElement {
            expanded_element,
            kind,
        }
    }

    pub fn expanded_element(&self) -> &AnyRsNamedElement {
        &self.expanded_element
    }

    /// The parent of the source element.
    pub fn parent(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        todo!()
    }

    pub fn icon(&self, db: &RoverDb) -> Option<RsIcon> {
        todo!()
    }

    pub fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }

    /// The kind of the expanded element as shown in usage views, e.g. `function`.
    pub fn type_name(&self, db: &RoverDb) -> String {
        todo!()
    }

    pub fn name_identifier(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    /// Renames the source element.
    pub fn set_name(&self, db: &RoverDb, editor: &mut SyntaxEditor, name: &str) {
        todo!()
    }
}
