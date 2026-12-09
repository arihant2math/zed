//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/common/RsMoveUtil.kt

use rover_core::psi::element::{
    AnyRsElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsElement,
};
use rover_core::psi::ext::{AnyRsQualifiedNamedElement, RsQualifiedNamedElementExt};
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsModDeclItem, RsPath, RsVisRestriction};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use super::ElementToMove;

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
        todo!()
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
        todo!()
    }

    pub fn to_rs_path_rs_code_fragment_factory(
        text: &str,
        code_fragment_factory: &RsCodeFragmentFactory<'_>,
        context: &AnyRsElement,
    ) -> Option<PsiNode<RsPath>> {
        todo!()
    }

    /// Parses `text` as a path in a new empty module placed in `context`.
    pub fn to_rs_path_in_empty_tmp_mod(
        text: &str,
        code_fragment_factory: &RsCodeFragmentFactory<'_>,
        psi_factory: &RsPsiFactory,
        context: &AnyRsMod,
    ) -> Option<PsiNode<RsPath>> {
        todo!()
    }

    pub fn is_absolute(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        todo!()
    }

    pub fn starts_with_super(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        todo!()
    }

    pub fn starts_with_self(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        todo!()
    }

    fn starts_with_c_self(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        todo!()
    }

    /// Like `text`, but without spaces and comments. Expected to be used for paths without type
    /// qualifiers and type arguments.
    pub fn text_normalized(db: &RoverDb, path: &PsiNode<RsPath>) -> String {
        todo!()
    }

    /// Whether `path` is simple: the targets of all its subpaths are modules (the target of
    /// the whole path can be a module or an item).
    ///
    /// Any outermost path has exactly one simple subpath: in `mod1::mod2::Struct1::method1`
    /// it is `mod1::mod2::Struct1`. Simple paths: `mod1::mod2::Struct1`, `mod1::mod2::func1`,
    /// `mod1::mod2::mod3` (when its parent is not a path). Not simple: `Struct1::func1`,
    /// `Vec::<i32>::new()`, `Self::Item1`.
    pub fn is_simple_path(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        todo!()
    }

    /// Creates `path_old` from `path_original`, see [`RsMoveReferenceInfo::path_old`].
    pub fn convert_from_path_original(
        db: &RoverDb,
        path_original: &AnyRsElement,
        code_fragment_factory: &RsCodeFragmentFactory<'_>,
    ) -> Option<PsiNode<RsPath>> {
        todo!()
    }

    /// Converts `mod1::mod2::Struct1::<T>` to `mod1::mod2::Struct1`; the original path is kept
    /// as [`RsMoveReferenceInfo::path_old_original`] and the type arguments are restored when
    /// the reference is retargeted.
    fn remove_type_arguments(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        code_fragment_factory: &RsCodeFragmentFactory<'_>,
    ) -> PsiNode<RsPath> {
        todo!()
    }

    pub fn resolves_to_and_accessible(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        target: &AnyRsQualifiedNamedElement,
    ) -> bool {
        todo!()
    }

    pub fn is_target_of_each_subpath_accessible(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        todo!()
    }

    /// The containing module of `element`, but the parent module for an inline module or a
    /// file (whose containing module is the module itself).
    pub fn containing_mod_strict(db: &RoverDb, element: &impl RsElement) -> Option<AnyRsMod> {
        todo!()
    }

    /// Inserts `element` as the last child of `mod_`, before the closing brace of an inline
    /// module.
    pub fn add_inner(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        mod_: &AnyRsMod,
        element: SyntaxElement,
    ) {
        todo!()
    }

    pub fn is_inside_moved_elements(
        db: &RoverDb,
        element: &impl RsElement,
        elements_to_move: &[ElementToMove],
    ) -> bool {
        todo!()
    }
}

/// The descendants of type `T` of the moved elements, excluding moved files and, unless
/// `process_inline_modules`, moved inline modules.
pub fn moved_elements_shallow_descendants_of_type<T: FromPsiNode>(
    db: &RoverDb,
    elements_to_move: &[ElementToMove],
    process_inline_modules: bool,
) -> Vec<T> {
    todo!()
}

/// The descendants of type `T` of the moved elements, including the descendants of the files
/// of the submodules of moved modules.
pub fn moved_elements_deep_descendants_of_type<T: FromPsiNode>(
    db: &RoverDb,
    elements_to_move: &[ElementToMove],
) -> Vec<T> {
    todo!()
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
        todo!()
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
    todo!()
}
