//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/structure/RsStructureViewModel.kt

use std::cmp::Ordering;

use indexmap::IndexMap;
use rover_base::icons::RsIcon;
use rover_base::text::TextSize;
use rover_core::presentation::PresentationData;
use rover_core::psi::element::{AnyRsElement, PsiNode, RsNode};
use rover_core::psi::rs_code_fragment::RsCodeFragment;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsPatBinding;
use rover_syntax::token_set::TokenSet;

use crate::framework::{Editor, NavigationTarget, StructureViewElement};
use crate::structure::{RsMacroExpandedFilter, RsNamedHandler, RsVisibilitySorter};

/// How a sorter or a filter of a tree view is shown, IntelliJ's `ActionPresentationData`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ActionPresentationData {
    pub text: String,
    pub description: Option<String>,
    pub icon: Option<RsIcon>,
}

impl ActionPresentationData {
    pub fn new(
        text: String,
        description: Option<String>,
        icon: Option<RsIcon>,
    ) -> ActionPresentationData {
        ActionPresentationData {
            text,
            description,
            icon,
        }
    }
}

/// An ordering of the structure view nodes the user can toggle, IntelliJ's `Sorter`.
pub trait Sorter {
    fn presentation(&self) -> ActionPresentationData;

    fn name(&self) -> &'static str;

    fn compare(
        &self,
        db: &RoverDb,
        a: &RsStructureViewElement,
        b: &RsStructureViewElement,
    ) -> Ordering;

    fn is_visible(&self) -> bool;
}

/// A filter of the structure view nodes the user can toggle, IntelliJ's `Filter`.
pub trait Filter {
    fn presentation(&self) -> ActionPresentationData;

    fn name(&self) -> &'static str;

    fn is_visible(&self, db: &RoverDb, tree_node: &RsStructureViewElement) -> bool;

    /// Whether the filter is applied when its toggle is off rather than on.
    fn is_reverted(&self) -> bool;
}

/// Sorts the nodes alphabetically by their presentable text, ignoring case, IntelliJ's
/// `Sorter.ALPHA_SORTER`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct AlphaSorter;

impl AlphaSorter {
    pub const ID: &str = "ALPHA_COMPARATOR";
}

impl Sorter for AlphaSorter {
    fn presentation(&self) -> ActionPresentationData {
        ActionPresentationData::new("Sort Alphabetically".to_owned(), None, None)
    }

    fn name(&self) -> &'static str {
        AlphaSorter::ID
    }

    fn compare(
        &self,
        db: &RoverDb,
        a: &RsStructureViewElement,
        b: &RsStructureViewElement,
    ) -> Ordering {
        todo!()
    }

    fn is_visible(&self) -> bool {
        true
    }
}

/// The structure view of a Rust file: its items, their members and fields.
pub struct RsStructureViewModel {
    file: RsFileBase,
    caret_offset: Option<TextSize>,
    root: RsStructureViewElement,
}

impl RsStructureViewModel {
    /// The kinds of the elements the caret position is mapped to in the view.
    pub const SUITABLE_CLASSES: TokenSet = TokenSet::new(&[
        SyntaxKind::IMPL_ITEM.raw(),
        SyntaxKind::MACRO.raw(),
        SyntaxKind::MACRO_2.raw(),
        SyntaxKind::FUNCTION.raw(),
    ])
    .union(RsNamedHandler::SUITABLE_CLASSES);

    pub fn new(
        editor: Option<&Editor>,
        file: RsFileBase,
        expand_macros: bool,
    ) -> RsStructureViewModel {
        let root = RsStructureViewElement::new(file_element(&file), expand_macros);
        RsStructureViewModel {
            file,
            caret_offset: editor.map(Editor::caret_offset),
            root,
        }
    }

    pub fn file(&self) -> &RsFileBase {
        &self.file
    }

    pub fn root(&self) -> &RsStructureViewElement {
        &self.root
    }

    /// Order of sorters matters: if both visibility and alpha sorters are active, we want to sort
    /// alphabetically within each privacy category, rather than by privacy within each alphabetic
    /// group, which is (mostly) a noop.
    pub fn sorters(&self) -> Vec<Box<dyn Sorter>> {
        vec![Box::new(RsVisibilitySorter), Box::new(AlphaSorter)]
    }

    pub fn filters(&self) -> Vec<Box<dyn Filter>> {
        vec![Box::new(RsMacroExpandedFilter)]
    }

    /// Whether `element` is one of [`RsStructureViewModel::SUITABLE_CLASSES`].
    pub fn is_suitable(&self, element: &PsiNode<RsNode>) -> bool {
        RsStructureViewModel::SUITABLE_CLASSES.contains(element.raw_kind())
    }

    /// The innermost suitable element containing the caret of the editor the model was created
    /// for.
    pub fn current_editor_element(&self, db: &RoverDb) -> Option<AnyRsElement> {
        todo!()
    }

    pub fn is_always_shows_plus(&self, element: &RsStructureViewElement) -> bool {
        matches!(element.value(), AnyRsElement::File(_))
    }

    pub fn is_always_leaf(&self, element: &RsStructureViewElement) -> bool {
        matches!(
            element.value(),
            AnyRsElement::NamedFieldDecl(_)
                | AnyRsElement::ModDeclItem(_)
                | AnyRsElement::Constant(_)
                | AnyRsElement::TypeAlias(_)
        )
    }
}

fn file_element(file: &RsFileBase) -> AnyRsElement {
    match file {
        RsFileBase::File(file) => file.clone().into(),
        RsFileBase::CodeFragment(fragment) => fragment.clone().into(),
    }
}

/// A node of the structure view: an element and, lazily, the elements nested in it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsStructureViewElement {
    psi: AnyRsElement,
    expand_macros: bool,
}

impl RsStructureViewElement {
    pub const NAME_KEY: &str = "name";
    pub const VISIBILITY_KEY: &str = "visibility";

    pub fn new(psi: AnyRsElement, expand_macros: bool) -> RsStructureViewElement {
        RsStructureViewElement { psi, expand_macros }
    }

    pub fn value(&self) -> &AnyRsElement {
        &self.psi
    }

    pub fn expand_macros(&self) -> bool {
        self.expand_macros
    }

    /// Where activating the node leads.
    pub fn navigate(&self, db: &RoverDb) -> Option<NavigationTarget> {
        todo!()
    }

    pub fn can_navigate(&self, db: &RoverDb) -> bool {
        todo!()
    }

    pub fn can_navigate_to_source(&self, db: &RoverDb) -> bool {
        todo!()
    }

    pub fn presentation(&self, db: &RoverDb) -> PresentationData {
        todo!()
    }

    pub fn children(&self, db: &RoverDb) -> Vec<RsStructureViewElement> {
        todo!()
    }

    /// The node and, recursively, its children as a framework structure view node.
    pub fn to_structure_view_element(&self, db: &RoverDb) -> StructureViewElement {
        todo!()
    }

    fn child_elements(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        todo!()
    }

    fn extract_items(
        &self,
        db: &RoverDb,
        items_and_macros: Vec<AnyRsElement>,
    ) -> Vec<AnyRsElement> {
        todo!()
    }

    /// Records the name and the visibility of the node for `RsStructureViewTest`; does nothing
    /// outside unit tests.
    pub fn put_info(&self, db: &RoverDb, info: &mut IndexMap<String, String>) {
        todo!()
    }
}

/// The bindings of the `let` declarations of a REPL fragment by name; for each name, only the
/// last binding is kept.
fn get_variables_declarations(
    db: &RoverDb,
    fragment: &RsCodeFragment,
) -> Vec<PsiNode<RsPatBinding>> {
    todo!()
}
