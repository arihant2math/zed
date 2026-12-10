//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/common/RsMoveUtil.kt

use rover_core::psi::element::set_tree_context;
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
};
use rover_core::psi::ext::{
    AnyRsFieldDecl, AnyRsItemsOwner, AnyRsQualifiedNamedElement, PathKind, RsElementExt, RsMod, RsModExt, RsPathExt,
    RsQualifiedNamedElement, RsQualifiedNamedElementExt, RsReferenceElement,
    RsReferenceElementBase, RsVisibilityRsVisibleExt, common_parent_mod,
};
use rover_core::psi::rs_code_fragment_factory::{RsCodeFragmentFactory, TMP_MOD_NAME};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::Namespaces;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsBlock, RsEnumVariant, RsModDeclItem, RsPath, RsUseItem, RsVisRestriction,
};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use super::ElementToMove;
use crate::utils::import::ImportUtilsRsItemsOwnerExt;

/// A usage found by the move refactoring.
pub enum RsMoveUsageInfo {
    RsModDeclUsageInfo(RsModDeclUsageInfo),
    RsPathUsageInfo(RsPathUsageInfo),
}

impl RsMoveUsageInfo {
    pub fn element(&self) -> AnyRsElement {
        match self {
            RsMoveUsageInfo::RsModDeclUsageInfo(usage) => usage.element.clone().into(),
            RsMoveUsageInfo::RsPathUsageInfo(usage) => usage.element.clone().into(),
        }
    }
}

/// The declaration `mod foo;` of a moved file `file`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsModDeclUsageInfo {
    pub element: PsiNode<RsModDeclItem>,
    pub file: RsFile,
}

impl RsModDeclUsageInfo {
    pub fn new(element: PsiNode<RsModDeclItem>, file: RsFile) -> RsModDeclUsageInfo {
        RsModDeclUsageInfo { element, file }
    }
}

/// A path referring to a moved element (or to an element inside a moved module).
pub struct RsPathUsageInfo {
    pub element: PsiNode<RsPath>,
    rs_reference: Box<dyn RsReference>,
    pub target: AnyRsQualifiedNamedElement,
    /// Set while preprocessing usages, see `RsMoveCommonProcessor::preprocess_usages`.
    pub reference_info: Option<RsMoveReferenceInfo>,
}

impl RsPathUsageInfo {
    pub fn new(
        element: PsiNode<RsPath>,
        rs_reference: Box<dyn RsReference>,
        target: AnyRsQualifiedNamedElement,
    ) -> RsPathUsageInfo {
        RsPathUsageInfo {
            element,
            rs_reference,
            target,
            reference_info: None,
        }
    }

    pub fn reference(&self) -> &dyn RsReference {
        &*self.rs_reference
    }
}

/// A reference that has to be updated by the move, together with the paths to replace it with.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsMoveReferenceInfo {
    /// A helper path created with [`RsCodeFragmentFactory`] from the real path
    /// [`RsMoveReferenceInfo::path_old_original`]. Usually both are equal, except for:
    /// 1. Paths with type arguments: `mod1::mod2::Struct1::<T, R>` (`path_old_original`) gives
    ///    `mod1::mod2::Struct1` (`path_old`), the type arguments are deleted.
    /// 2. Paths to nullary enum variants in bindings (`None => ...`), which are parsed as
    ///    `RsPatIdent`: `path_old` is a one-segment path with the same text.
    ///
    /// Mutable because the path can be inside moved elements, so it changes after the move.
    pub path_old: PsiNode<RsPath>,
    /// An `RsPath` or an `RsPatIdent`.
    pub path_old_original: AnyRsElement,
    /// `None` means that no accessible path was found.
    pub path_new_accessible: Option<PsiNode<RsPath>>,
    /// The path to use when `path_new_accessible` is `None` (if the user chooses to continue
    /// despite the conflicts).
    pub path_new_fallback: Option<PsiNode<RsPath>>,
    /// The target of `path_old`. Mutable because it can be inside moved elements, so it changes
    /// after the move.
    pub target: AnyRsQualifiedNamedElement,
    pub force_replace_directly: bool,
}

impl RsMoveReferenceInfo {
    pub fn new(
        path_old: PsiNode<RsPath>,
        path_old_original: AnyRsElement,
        path_new_accessible: Option<PsiNode<RsPath>>,
        path_new_fallback: Option<PsiNode<RsPath>>,
        target: AnyRsQualifiedNamedElement,
        force_replace_directly: bool,
    ) -> RsMoveReferenceInfo {
        RsMoveReferenceInfo {
            path_old,
            path_old_original,
            path_new_accessible,
            path_new_fallback,
            target,
            force_replace_directly,
        }
    }

    pub fn path_new(&self) -> Option<&PsiNode<RsPath>> {
        self.path_new_accessible
            .as_ref()
            .or(self.path_new_fallback.as_ref())
    }

    pub fn is_inside_use_directive(&self, db: &RoverDb) -> bool {
        self.path_old_original
            .ancestor_strict::<PsiNode<RsUseItem>>(db)
            .is_some()
    }

    pub fn to_string(&self, db: &RoverDb) -> String {
        format!(
            "'{}' → '{}'",
            self.path_old.text(db),
            self.target.qualified_name(db).unwrap_or_default()
        )
    }
}

/// Helpers of the move refactoring.
pub struct RsMoveUtil;

impl RsMoveUtil {
    pub fn to_rs_path_rs_psi_factory(
        text: &str,
        psi_factory: &RsPsiFactory,
    ) -> Option<PsiNode<RsPath>> {
        match psi_factory.try_create_path(text, PathParsingMode::Type) {
            Some(path) => Some(PsiNode::new(path)),
            None => {
                tracing::error!("Can't create RsPath from '{text}'");
                None
            }
        }
    }

    pub fn to_rs_path_rs_code_fragment_factory(
        text: &str,
        code_fragment_factory: &RsCodeFragmentFactory<'_>,
        context: &AnyRsElement,
    ) -> Option<PsiNode<RsPath>> {
        let path = code_fragment_factory.create_path(
            text,
            context,
            PathParsingMode::Type,
            Namespaces::TYPES_N_VALUES,
        );
        if path.is_none() {
            tracing::error!("Can't create RsPath from '{text}' in context {context:?}");
        }
        path
    }

    /// Parses `text` as a path in a new empty module placed in `context`.
    pub fn to_rs_path_in_empty_tmp_mod(
        text: &str,
        code_fragment_factory: &RsCodeFragmentFactory<'_>,
        psi_factory: &RsPsiFactory,
        context: &AnyRsMod,
    ) -> Option<PsiNode<RsPath>> {
        let mod_item = psi_factory.create_mod_item(TMP_MOD_NAME, "");
        set_tree_context(&mod_item.syntax().root(), context.clone().into());
        let mod_element = AnyRsElement::from_psi_node(PsiNode::new(mod_item).upcast())?;
        RsMoveUtil::to_rs_path_rs_code_fragment_factory(text, code_fragment_factory, &mod_element)
    }

    pub fn is_absolute(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        let base_path = path.base_path(db);
        if base_path.has_colon_colon(db) {
            return true;
        }
        if RsMoveUtil::starts_with_super(db, path) {
            return false;
        }

        let Some(base_path_target) = base_path
            .reference(db)
            .and_then(|reference| reference.resolve(db))
            .and_then(|target| target.cast::<AnyRsMod>())
        else {
            return false;
        };
        base_path_target.is_crate_root(db)
    }

    pub fn starts_with_super(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        path.base_path(db).reference_name(db).as_deref() == Some("super")
    }

    pub fn starts_with_self(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        path.base_path(db).reference_name(db).as_deref() == Some("self")
    }

    fn starts_with_c_self(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        path.base_path(db).reference_name(db).as_deref() == Some("Self")
    }

    /// Like `text`, but without spaces and comments. Expected to be used for paths without type
    /// qualifiers and type arguments.
    pub fn text_normalized(db: &RoverDb, path: &PsiNode<RsPath>) -> String {
        let mut result = String::new();
        if let Some(qualifier) = path.path(db) {
            result.push_str(&RsMoveUtil::text_normalized(db, &qualifier));
        }
        if let Some(coloncolon) = path.syntax_node(db).coloncolon() {
            result.push_str(coloncolon.text());
        }
        if let Some(reference_name) = RsReferenceElementBase::reference_name(path, db) {
            result.push_str(&reference_name);
        }
        result
    }

    /// Whether `path` is simple: the targets of all its subpaths are modules (the target of
    /// the whole path can be a module or an item).
    ///
    /// Any outermost path has exactly one simple subpath: in `mod1::mod2::Struct1::method1`
    /// it is `mod1::mod2::Struct1`. Simple paths: `mod1::mod2::Struct1`, `mod1::mod2::func1`,
    /// `mod1::mod2::mod3` (when its parent is not a path). Not simple: `Struct1::func1`,
    /// `Vec::<i32>::new()`, `Self::Item1`.
    pub fn is_simple_path(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        // TODO: don't ignore `self::`, only `Self::` ?
        if RsMoveUtil::starts_with_self(db, path) || RsMoveUtil::starts_with_c_self(db, path) {
            return false;
        }
        let Some(target) = resolve_path(db, path) else {
            return false;
        };
        if target.cast::<AnyRsMod>().is_some()
            && path
                .parent(db)
                .is_some_and(|parent| parent.cast::<RsPath>().is_some())
        {
            return false;
        }

        std::iter::successors(path.path(db), |subpath| subpath.path(db)).all(|subpath| {
            resolve_path(db, &subpath).is_some_and(|target| target.cast::<AnyRsMod>().is_some())
        })
    }

    /// Creates `path_old` from `path_original`, see [`RsMoveReferenceInfo::path_old`].
    pub fn convert_from_path_original(
        db: &RoverDb,
        path_original: &AnyRsElement,
        code_fragment_factory: &RsCodeFragmentFactory<'_>,
    ) -> Option<PsiNode<RsPath>> {
        match path_original {
            AnyRsElement::Path(path) => Some(RsMoveUtil::remove_type_arguments(
                db,
                path,
                code_fragment_factory,
            )),
            AnyRsElement::PatIdent(_) => {
                let context = path_original
                    .context(db)
                    .and_then(|context| AnyRsElement::from_psi_node(context))
                    .unwrap_or_else(|| path_original.clone());
                code_fragment_factory.create_path(
                    &path_original.text(db),
                    &context,
                    PathParsingMode::Type,
                    Namespaces::TYPES_N_VALUES,
                )
            }
            _ => {
                tracing::error!(
                    "unexpected path_original: {path_original:?}, text={}",
                    path_original.text(db)
                );
                None
            }
        }
    }

    /// Converts `mod1::mod2::Struct1::<T>` to `mod1::mod2::Struct1`; the original path is kept
    /// as [`RsMoveReferenceInfo::path_old_original`] and the type arguments are restored when
    /// the reference is retargeted.
    fn remove_type_arguments(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        code_fragment_factory: &RsCodeFragmentFactory<'_>,
    ) -> PsiNode<RsPath> {
        let Some(type_arguments) = path.type_argument_list(db) else {
            return path.clone();
        };

        let path_start = path.text_range().start();
        let range = type_arguments.text_range();
        let mut text = path.text(db);
        text.replace_range(
            usize::from(range.start() - path_start)..usize::from(range.end() - path_start),
            "",
        );

        let context = path
            .context(db)
            .and_then(|context| AnyRsElement::from_psi_node(context))
            .or_else(|| AnyRsElement::from_psi_node(path.psi()));
        context
            .and_then(|context| {
                RsMoveUtil::to_rs_path_rs_code_fragment_factory(
                    &text,
                    code_fragment_factory,
                    &context,
                )
            })
            .unwrap_or_else(|| path.clone())
    }

    pub fn resolves_to_and_accessible(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        target: &AnyRsQualifiedNamedElement,
    ) -> bool {
        let Some(reference) = path.reference(db) else {
            return false;
        };
        let Some(target) = AnyRsElement::from_psi_node(target.psi()) else {
            return false;
        };
        if !reference.is_reference_to(db, &target) {
            return false;
        }
        RsMoveUtil::is_target_of_each_subpath_accessible(db, path)
    }

    pub fn is_target_of_each_subpath_accessible(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        let Some(containing_mod) = path.containing_mod(db) else {
            return false;
        };
        let subpaths = std::iter::successors(Some(path.clone()), |subpath| subpath.path(db));
        for subpath in subpaths {
            let Some(target) = resolve_path(db, &subpath) else {
                continue;
            };
            if is_visible_from(db, &target, &containing_mod) == Some(false) {
                return false;
            }
        }
        true
    }

    /// The containing module of `element`, but the parent module for an inline module or a
    /// file (whose containing module is the module itself).
    pub fn containing_mod_strict(db: &RoverDb, element: &impl RsElement) -> Option<AnyRsMod> {
        match AnyRsMod::from_psi_node(element.psi()) {
            Some(mod_) => mod_.super_(db).or(Some(mod_)),
            None => element.containing_mod(db),
        }
    }

    /// Inserts `element` as the last child of `mod_`, before the closing brace of an inline
    /// module.
    pub fn add_inner(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        mod_: &AnyRsMod,
        element: SyntaxElement,
    ) {
        match mod_ {
            AnyRsMod::ModItem(mod_item) => match mod_item.syntax_node(db).rbrace() {
                Some(rbrace) => editor.insert_before(rbrace, element),
                None => editor.append_child(&mod_item.syntax(db), element),
            },
            AnyRsMod::File(file) => editor.append_child(&file.syntax(db), element),
        }
    }

    pub fn is_inside_moved_elements(
        db: &RoverDb,
        element: &impl RsElement,
        elements_to_move: &[ElementToMove],
    ) -> bool {
        if let Some(RsFileBase::CodeFragment(_)) = element.containing_file(db) {
            tracing::error!("Unexpected containing file: a code fragment");
        }
        elements_to_move.iter().any(|it| match it {
            ElementToMove::ItemToMove(item) => item.is_ancestor_of(db, element),
            ElementToMove::ModToMove(mod_) => element
                .containing_mod_or_self(db)
                .is_some_and(|containing| containing.super_mods(db).contains(mod_)),
        })
    }
}

/// The descendants of type `T` of the moved elements, excluding moved files and, unless
/// `process_inline_modules`, moved inline modules.
pub fn moved_elements_shallow_descendants_of_type<T: FromPsiNode>(
    db: &RoverDb,
    elements_to_move: &[ElementToMove],
    process_inline_modules: bool,
) -> Vec<T> {
    elements_to_move
        .iter()
        .flat_map(|it| {
            let element = it.element();
            let is_mod = element.cast::<AnyRsMod>().is_some();
            if matches!(element, AnyRsElement::File(_)) || (!process_inline_modules && is_mod) {
                return Vec::new();
            }
            descendants_or_self(db, &element)
        })
        .collect()
}

/// The descendants of type `T` of the moved elements, including the descendants of the files
/// of the submodules of moved modules.
pub fn moved_elements_deep_descendants_of_type<T: FromPsiNode>(
    db: &RoverDb,
    elements_to_move: &[ElementToMove],
) -> Vec<T> {
    let mut result = Vec::new();
    for element_to_move in elements_to_move {
        match element_to_move {
            ElementToMove::ItemToMove(item) => {
                result.extend(descendants_or_self(db, item));
            }
            ElementToMove::ModToMove(mod_) => {
                let child_modules: Vec<_> = mod_
                    .child_modules(db)
                    .into_iter()
                    .filter(|it| it.tree_id() != mod_.tree_id())
                    .map(ElementToMove::ModToMove)
                    .collect();
                result.extend(descendants_or_self(db, mod_));
                result.extend(moved_elements_deep_descendants_of_type(db, &child_modules));
            }
        }
    }
    result
}

pub trait RsMoveUtilExt {
    /// Updates the `pub(in path)` visibility restriction: `path` is replaced with the common
    /// parent module of `new_parent` and the old target of `path`.
    fn update_scope_if_necessary(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        psi_factory: &RsPsiFactory,
        new_parent: &AnyRsMod,
    );
}

impl RsMoveUtilExt for PsiNode<RsVisRestriction> {
    fn update_scope_if_necessary(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        psi_factory: &RsPsiFactory,
        new_parent: &AnyRsMod,
    ) {
        if self.crate_root(db) == new_parent.crate_root(db) {
            let Some(path) = self.path(db) else {
                return;
            };
            if path.path_kind(db) == PathKind::Self_ {
                // `pub(self)`
                return;
            }
            // TODO: pass `old_scope` as parameter?
            let Some(old_scope) = resolve_path(db, &path).and_then(|it| it.cast::<AnyRsMod>())
            else {
                return;
            };
            let Some(new_scope) = common_parent_mod(db, &old_scope, new_parent) else {
                return;
            };
            let Some(new_scope_path) = new_scope.crate_relative_path(db) else {
                return;
            };
            let new_vis_restriction =
                psi_factory.create_vis_restriction(&format!("crate{new_scope_path}"));
            editor.replace(self.syntax(db), new_vis_restriction.syntax().clone());
        } else {
            // `RsVisibility` has text `pub(in path)`;
            // after removing `RsVisRestriction` it will be changed to `pub`
            editor.delete(self.syntax(db));
        }
    }
}

/// Adds `use use_path [as alias];` to the innermost block with imports around `context`, or
/// to the containing module of `context`.
pub fn add_import(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    psi_factory: &RsPsiFactory,
    context: &AnyRsElement,
    use_path: &str,
    alias: Option<&str>,
) {
    if !use_path.contains("::") {
        return;
    }
    debug_assert!(context.cast::<AnyRsMod>().is_none());
    let use_item = PsiNode::new(psi_factory.create_use_item(use_path, "", alias));
    match import_block_scope(db, context) {
        Some(block) => block.insert_use_item_rs_use_item(db, editor, psi_factory, &use_item),
        None => {
            if let Some(containing_mod) = context.containing_mod(db) {
                containing_mod.insert_use_item_rs_use_item(db, editor, psi_factory, &use_item);
            }
        }
    }
}

/// The scope [`add_import`] inserts the import for `context` into.
pub fn import_scope(db: &RoverDb, context: &AnyRsElement) -> Option<AnyRsItemsOwner> {
    match import_block_scope(db, context) {
        Some(block) => Some(AnyRsItemsOwner::Block(block)),
        None => context.containing_mod(db)?.cast::<AnyRsItemsOwner>(),
    }
}

fn import_block_scope(db: &RoverDb, context: &AnyRsElement) -> Option<PsiNode<RsBlock>> {
    context
        .ancestors_of_type::<PsiNode<RsBlock>>(db)
        .find(|block| block.child_of_type::<PsiNode<RsUseItem>>(db).is_some())
}

fn resolve_path(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<AnyRsElement> {
    path.reference(db)?.resolve(db)
}

/// Whether `element` is visible from `mod_`, or `None` if the element has no visibility.
fn is_visible_from(db: &RoverDb, element: &AnyRsElement, mod_: &AnyRsMod) -> Option<bool> {
    if let Some(it) = element.cast::<AnyRsMod>() {
        return Some(it.is_visible_from(db, mod_));
    }
    if let Some(it) = element.cast::<AnyRsItemElement>() {
        return Some(it.is_visible_from(db, mod_));
    }
    if let Some(it) = element.cast::<AnyRsFieldDecl>() {
        return Some(it.is_visible_from(db, mod_));
    }
    if let Some(it) = element.cast::<PsiNode<RsEnumVariant>>() {
        return Some(it.is_visible_from(db, mod_));
    }
    None
}

/// The descendants of type `T` of `element`, the element itself included.
fn descendants_or_self<T: FromPsiNode>(db: &RoverDb, element: &impl PsiElement) -> Vec<T> {
    element
        .syntax(db)
        .descendants()
        .filter_map(|node| T::from_psi_node(PsiNode::new(RsNode::from(node))))
        .collect()
}
