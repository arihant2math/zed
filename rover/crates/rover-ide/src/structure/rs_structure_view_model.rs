//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/structure/RsStructureViewModel.kt

use std::cmp::Ordering;

use indexmap::IndexMap;
use rover_base::icons::RsIcon;
use rover_base::ids::FileId;
use rover_base::openapiext::is_unit_test_mode;
use rover_base::text::{TextRange, TextSize};
use rover_core::macros::RsExpandedElementPsiElementExt;
use rover_core::presentation::{
    PresentationData, get_presentation_for_structure,
    get_presentation_for_structure_without_text_attributes,
};
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, AnyRsNamedElement, FILE_KINDS, FromPsiNode,
    PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{
    AnyRsFieldsOwner, AnyRsTraitOrImpl, RsAbstractable, RsAbstractableExt, RsEnumItemExt,
    RsFieldDecl, RsFieldDeclExt, RsFunctionExt, RsItemsOwnerExt, RsMacroCallExt, RsNamedElement,
    RsTraitOrImplExt, RsVisStubKind, RsVisibilityOwner, RsVisibilityRsVisExt,
};
use rover_core::psi::rs_code_fragment::{CodeFragmentKind, RsCodeFragment};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsLetDecl, RsPatBinding};
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_set::TokenSet;

use crate::console::console_input_code_fragment;
use crate::framework::{Editor, NavigationTarget, StructureViewElement, find_element_at};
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
        compare_ignore_case(&sort_key(db, a), &sort_key(db, b))
    }

    fn is_visible(&self) -> bool {
        true
    }
}

fn sort_key(db: &RoverDb, element: &RsStructureViewElement) -> String {
    element
        .presentation(db)
        .presentable_text
        .unwrap_or_default()
}

/// Compares strings like Java's `String.compareToIgnoreCase`: by UTF-16 code units, upper-cased
/// and then lower-cased.
fn compare_ignore_case(a: &str, b: &str) -> Ordering {
    fn single(mut chars: impl Iterator<Item = char>) -> Option<char> {
        let first = chars.next()?;
        chars.next().is_none().then_some(first)
    }

    fn fold(unit: u16) -> u16 {
        let Some(c) = char::from_u32(u32::from(unit)) else {
            return unit;
        };
        let upper = single(c.to_uppercase()).unwrap_or(c);
        let lower = single(upper.to_lowercase()).unwrap_or(upper);
        u16::try_from(u32::from(lower)).unwrap_or(unit)
    }

    a.encode_utf16().map(fold).cmp(b.encode_utf16().map(fold))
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
        let offset = self.caret_offset?;
        let root = file_element(&self.file).syntax(db);
        let find_acceptable = |offset| {
            let token = find_element_at(&root, offset)?;
            let start = AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(token.parent()?)))?;
            start
                .ancestors(db)
                .take_while(|node| !FILE_KINDS.contains(node.raw_kind()))
                .filter(|node| RsStructureViewModel::SUITABLE_CLASSES.contains(node.raw_kind()))
                .find_map(AnyRsElement::from_psi_node)
        };
        let o1 = find_acceptable(offset);
        let o2 = if offset == TextSize::ZERO {
            o1.clone()
        } else {
            find_acceptable(offset - TextSize::new(1))
        };
        match (&o1, &o2) {
            (Some(e1), Some(e2)) if e1 != e2 && e1.is_ancestor_of(db, e2) => o2,
            _ => o1,
        }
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
        let (file_id, full_range, focus_range) = self.navigation_ranges(db, true)?;
        let psi = self.psi.psi();
        let name = AnyRsNamedElement::from_psi_node(psi.clone())
            .and_then(|named| named.name(db))
            .unwrap_or_default();
        let mut target = NavigationTarget::new(file_id, full_range, name);
        target.focus_range = focus_range;
        target.kind = self.presentation(db).icon.map(|icon| icon.kind);
        target.element = Some(psi.node_key());
        Some(target)
    }

    /// The file, the full range and the focus range of [`Self::navigate`]. The macro call the
    /// element is expanded from is only looked up if `maybe_expanded`.
    fn navigation_ranges(
        &self,
        db: &RoverDb,
        maybe_expanded: bool,
    ) -> Option<(FileId, TextRange, Option<TextRange>)> {
        let psi = self.psi.psi();
        let macro_target = if maybe_expanded {
            psi.find_navigation_target_if_macro_expansion(db)
        } else {
            None
        };
        Some(match macro_target {
            Some(SyntaxElement::Node(node)) => (node.file_id()?, node.text_range(), None),
            Some(SyntaxElement::Token(token)) => (
                token.file_id()?,
                token.text_range(),
                Some(token.text_range()),
            ),
            None => (
                psi.file_id()?,
                psi.text_range(),
                support::token(&psi.syntax(db), SyntaxKind::IDENTIFIER.raw())
                    .map(|identifier| identifier.text_range()),
            ),
        })
    }

    pub fn can_navigate(&self, db: &RoverDb) -> bool {
        self.navigate(db).is_some()
    }

    pub fn can_navigate_to_source(&self, db: &RoverDb) -> bool {
        self.can_navigate(db)
    }

    pub fn presentation(&self, db: &RoverDb) -> PresentationData {
        get_presentation_for_structure(db, &self.shown_psi(db))
    }

    /// The element the node shows: the console input is shown as the REPL code fragment
    /// `RustParserDefinition` makes of it.
    fn shown_psi(&self, db: &RoverDb) -> AnyRsElement {
        RsFile::from_psi_node(self.psi.psi())
            .and_then(|file| console_input_code_fragment(db, &file))
            .map_or_else(|| self.psi.clone(), |fragment| fragment.into())
    }

    pub fn children(&self, db: &RoverDb) -> Vec<RsStructureViewElement> {
        self.child_elements(db)
            .into_iter()
            .map(|element| RsStructureViewElement::new(element, self.expand_macros))
            .collect()
    }

    /// The node and, recursively, its children as a framework structure view node.
    pub fn to_structure_view_element(&self, db: &RoverDb) -> StructureViewElement {
        self.to_structure_view_element_in(db, true)
    }

    /// Without macro expansion, the children of an element that is not expanded from a macro
    /// are not expanded from a macro either, so the lookup is skipped for them.
    fn to_structure_view_element_in(
        &self,
        db: &RoverDb,
        maybe_expanded: bool,
    ) -> StructureViewElement {
        let is_expanded = maybe_expanded && self.psi.is_expanded_from_macro(db);
        let presentation =
            get_presentation_for_structure_without_text_attributes(db, &self.shown_psi(db));
        let range = self.psi.text_range();
        let navigation_offset = self
            .navigation_ranges(db, is_expanded)
            .map_or(range.start(), |(_, full_range, focus_range)| {
                focus_range.unwrap_or(full_range).start()
            });
        let children_maybe_expanded = is_expanded || self.expand_macros;
        StructureViewElement {
            presentable_text: presentation.presentable_text.unwrap_or_default(),
            location_string: presentation.location_string,
            icon: presentation.icon,
            range,
            navigation_offset,
            is_public: matches!(
                visibility_mark(db, &self.psi),
                Some(VisibilityMark::Public | VisibilityMark::Restricted)
            ),
            children: self
                .children(db)
                .iter()
                .map(|child| child.to_structure_view_element_in(db, children_maybe_expanded))
                .collect(),
        }
    }

    fn child_elements(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        let psi = &self.shown_psi(db);
        match psi {
            AnyRsElement::EnumItem(enum_item) => enum_item
                .variants(db)
                .into_iter()
                .filter_map(into_element)
                .collect(),
            AnyRsElement::StructItem(_) | AnyRsElement::EnumVariant(_) => {
                let block_fields = match psi {
                    AnyRsElement::StructItem(struct_item) => struct_item.block_fields(db),
                    AnyRsElement::EnumVariant(variant) => variant.block_fields(db),
                    _ => None,
                };
                block_fields
                    .map(|fields| fields.named_field_decl_list(db))
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(into_element)
                    .collect()
            }
            AnyRsElement::Function(function) => function
                .block(db)
                .map(|block| self.extract_items(db, block.items_and_macros(db)))
                .unwrap_or_default(),
            AnyRsElement::ReplCodeFragmentElement(_) => {
                let Some(fragment) = RsCodeFragment::from_psi_node(psi.psi())
                    .filter(|fragment| fragment.kind() == CodeFragmentKind::Repl)
                else {
                    return Vec::new();
                };
                let named = fragment
                    .named_elements_unique()
                    .into_values()
                    .filter_map(into_element);
                let variables = get_variables_declarations(db, &fragment)
                    .into_iter()
                    .filter_map(into_element);
                named.chain(variables).collect()
            }
            _ => {
                if let Some(trait_or_impl) = AnyRsTraitOrImpl::from_psi_node(psi.psi()) {
                    let members = if self.expand_macros {
                        trait_or_impl.expanded_members(db)
                    } else {
                        trait_or_impl.explicit_members(db)
                    };
                    members.into_iter().filter_map(into_element).collect()
                } else if let Some(mod_) = AnyRsMod::from_psi_node(psi.psi()) {
                    self.extract_items(db, mod_.items_and_macros(db))
                } else {
                    Vec::new()
                }
            }
        }
    }

    fn extract_items(
        &self,
        db: &RoverDb,
        items_and_macros: Vec<AnyRsElement>,
    ) -> Vec<AnyRsElement> {
        let mut result = Vec::new();
        for item in items_and_macros {
            match &item {
                AnyRsElement::ForeignModItem(foreign_mod) => {
                    result.extend(
                        self.extract_items(db, foreign_mod.children_of_type::<AnyRsElement>(db)),
                    );
                }
                AnyRsElement::MacroCall(call) => {
                    if self.expand_macros {
                        result.extend(self.extract_items(db, call.expansion_flatten(db)));
                    }
                }
                AnyRsElement::UseItem(_) => {}
                AnyRsElement::Macro(_) => result.push(item),
                _ => {
                    if AnyRsItemElement::can_cast(item.raw_kind()) {
                        result.push(item);
                    }
                }
            }
        }
        result
    }

    /// Records the name and the visibility of the node for `RsStructureViewTest`; does nothing
    /// outside unit tests.
    pub fn put_info(&self, db: &RoverDb, info: &mut IndexMap<String, String>) {
        if !is_unit_test_mode() {
            return;
        }
        let presentation = self.presentation(db);
        info.insert(
            RsStructureViewElement::NAME_KEY.to_owned(),
            presentation.presentable_text.unwrap_or_default(),
        );
        let visibility = match visibility_mark(db, &self.psi) {
            Some(VisibilityMark::Public) => "public",
            Some(VisibilityMark::Private) => "private",
            Some(VisibilityMark::Restricted) => "restricted",
            None => "none",
        };
        info.insert(
            RsStructureViewElement::VISIBILITY_KEY.to_owned(),
            visibility.to_owned(),
        );
    }
}

fn into_element(element: impl PsiElement) -> Option<AnyRsElement> {
    AnyRsElement::from_psi_node(element.psi())
}

/// The visibility marker the icon of an element carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VisibilityMark {
    Public,
    Restricted,
    Private,
}

fn owner_mark(db: &RoverDb, owner: &impl RsVisibilityOwner) -> VisibilityMark {
    match owner.vis(db).map(|vis| vis.stub_kind(db)) {
        Some(RsVisStubKind::Pub) => VisibilityMark::Public,
        Some(RsVisStubKind::Crate | RsVisStubKind::Restricted) => VisibilityMark::Restricted,
        None => VisibilityMark::Private,
    }
}

/// The marker for abstractable items; those of traits and trait impls have none.
fn abstractable_mark<T: RsAbstractable + RsVisibilityOwner>(
    db: &RoverDb,
    item: &T,
) -> Option<VisibilityMark> {
    let owner = item.owner(db);
    if owner.is_impl_or_trait() && !owner.is_inherent_impl() {
        return None;
    }
    Some(owner_mark(db, item))
}

fn field_mark<T: RsFieldDecl + RsVisibilityOwner>(
    db: &RoverDb,
    field: &T,
) -> Option<VisibilityMark> {
    if matches!(field.owner(db), Some(AnyRsFieldsOwner::EnumVariant(_))) {
        return None;
    }
    Some(owner_mark(db, field))
}

/// The visibility marker of the icon of the element in the structure view, `None` if its icon
/// has none.
fn visibility_mark(db: &RoverDb, element: &AnyRsElement) -> Option<VisibilityMark> {
    match element {
        AnyRsElement::Constant(it) => abstractable_mark(db, it),
        AnyRsElement::Function(it) => abstractable_mark(db, it),
        AnyRsElement::TypeAlias(it) => abstractable_mark(db, it),
        AnyRsElement::NamedFieldDecl(it) => field_mark(db, it),
        AnyRsElement::TupleFieldDecl(it) => field_mark(db, it),
        AnyRsElement::EnumItem(it) => Some(owner_mark(db, it)),
        AnyRsElement::StructItem(it) => Some(owner_mark(db, it)),
        AnyRsElement::TraitItem(it) => Some(owner_mark(db, it)),
        AnyRsElement::TraitAlias(it) => Some(owner_mark(db, it)),
        AnyRsElement::ModItem(it) => Some(owner_mark(db, it)),
        AnyRsElement::ModDeclItem(it) => Some(owner_mark(db, it)),
        AnyRsElement::Macro2(it) => Some(owner_mark(db, it)),
        _ => None,
    }
}

/// The bindings of the `let` declarations of a REPL fragment by name; for each name, only the
/// last binding is kept.
fn get_variables_declarations(
    db: &RoverDb,
    fragment: &RsCodeFragment,
) -> Vec<PsiNode<RsPatBinding>> {
    let mut variables: IndexMap<String, PsiNode<RsPatBinding>> = IndexMap::new();
    for let_decl in fragment.psi().children_of_type::<PsiNode<RsLetDecl>>(db) {
        let Some(pat) = let_decl.syntax_node(db).pat() else {
            continue;
        };
        for node in pat.syntax().descendants().skip(1) {
            let Some(binding) = RsPatBinding::cast(node) else {
                continue;
            };
            let binding = PsiNode::new(binding);
            let Some(name) = binding.name(db) else {
                continue;
            };
            variables.insert(name.to_string(), binding);
        }
    }
    variables.into_values().collect()
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::compare_ignore_case;

    #[test]
    fn compares_ignoring_case() {
        assert_eq!(compare_ignore_case("foo", "FOO"), Ordering::Equal);
        assert_eq!(compare_ignore_case("Bar", "foo"), Ordering::Less);
        assert_eq!(compare_ignore_case("foo", "foobar"), Ordering::Less);
        assert_eq!(compare_ignore_case("b", "A"), Ordering::Greater);
        assert_eq!(compare_ignore_case("", "a"), Ordering::Less);
    }
}
