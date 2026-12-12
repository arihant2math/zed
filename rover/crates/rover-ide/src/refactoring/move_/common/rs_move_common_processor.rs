//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/common/RsMoveCommonProcessor.kt

use std::cell::RefCell;
use std::hash::Hash;
use std::panic::AssertUnwindSafe;
use std::rc::Rc;
use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::cancel::Cancelled;
use rover_base::ids::{FileId, TreeId};
use rover_base::stdext::MultiMap;
use rover_base::text::{TextRange, TextSize};
use rover_core::import::RsImportHelper;
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode,
    RsElement, RsNode,
};
use rover_core::psi::ext::{
    AnyRsMacroDefinitionBase, AnyRsQualifiedNamedElement, RsElementExt, RsNamedElement, RsPathExt,
    RsQualifiedNamedElement, RsQualifiedNamedElementExt, RsReferenceElement, RsVisibility,
    RsVisibilityOwner, RsVisible,
};
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_db::{GlobalSearchScope, RoverDb};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsModDeclItem, RsPatIdent, RsPath, RsUseGroup, RsVisRestriction,
};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::ptr::SyntaxNodePtr;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::{Indel, TextEdit};
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

use super::{
    RsModDeclUsageInfo, RsMoveConflictsDetector, RsMovePathHelper, RsMoveReferenceInfo,
    RsMoveRetargetReferencesProcessor, RsMoveTraitMethodsProcessor, RsMoveUsageInfo, RsMoveUtil,
    RsMoveUtilExt, RsPathUsageInfo, moved_elements_deep_descendants_of_type,
    moved_elements_shallow_descendants_of_type,
};
use crate::fixes::make_public_fix::MakePublicFix;
use crate::framework::action::{ActionContext, LocalQuickFix};

/// An element moved by the move refactoring: a top level item, or a module (an inline module
/// or a file).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ElementToMove {
    ItemToMove(AnyRsItemElement),
    ModToMove(AnyRsMod),
}

impl ElementToMove {
    pub fn element(&self) -> AnyRsElement {
        match self {
            ElementToMove::ItemToMove(item) => item.clone().into(),
            ElementToMove::ModToMove(mod_) => mod_.clone().into(),
        }
    }

    pub fn from_item(item: AnyRsItemElement) -> ElementToMove {
        match item {
            AnyRsItemElement::ModItem(mod_) => ElementToMove::ModToMove(AnyRsMod::ModItem(mod_)),
            item => ElementToMove::ItemToMove(item),
        }
    }
}

/// Why a move can't be performed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum RsMoveError {
    #[error("No items to move")]
    NoItemsToMove,
    #[error("Elements to move must belong to single parent mod")]
    MultipleSourceMods,
    #[error("Source and destination modules should be different")]
    SameSourceAndTargetMod,
}

/// The part of the move refactoring shared by moving files and moving top level items.
///
/// 1. Check conflicts (the target module already has an item with the same name).
/// 2. Check visibility conflicts: the targets of all references (paths, struct/enum fields in
///    literals and patterns, method calls) from moved items (to the old module and to other
///    modules) and to moved items (from the old module and from other modules) must remain
///    accessible after the move.
/// 3. Update the `pub(in path)` visibility restrictions of moved items.
/// 4. Move the items, making them public if necessary.
/// 5. Update outside references (from moved items): replace relative paths (`super::`), add
///    necessary imports (including trait imports for trait methods), and replace paths that
///    don't resolve any more (e.g. absolute paths that now need to go through reexports).
/// 6. Update inside references (to moved items): change existing imports (removing those in the
///    new module) and fix unresolved paths (including trait methods).
///
/// Each reference is described by an [`RsMoveReferenceInfo`], which gives the new path to
/// replace its old path with. [`RsMoveCommonProcessor::find_usages`] finds the usages,
/// [`RsMoveCommonProcessor::preprocess_usages`] creates reference infos for them and checks
/// visibility conflicts, and [`RsMoveCommonProcessor::perform_refactoring`] moves the elements
/// and updates the references with [`super::RsMoveRetargetReferencesProcessor`].
pub struct RsMoveCommonProcessor<'db> {
    pub db: &'db RoverDb,
    elements_to_move: Vec<ElementToMove>,
    target_mod: AnyRsMod,
    psi_factory: RsPsiFactory,
    code_fragment_factory: RsCodeFragmentFactory<'db>,
    source_mod: AnyRsMod,
    path_helper: Rc<RsMovePathHelper<'db>>,
    conflicts_detector: Option<RsMoveConflictsDetector<'db>>,
    trait_methods_processor: RsMoveTraitMethodsProcessor<'db>,
    outside_references: Vec<RsMoveReferenceInfo>,
    /// The old paths of all references (`RsPath`s, or `RsPatIdent`s for nullary enum variants
    /// in bindings), recorded before the move so that they (or their copies in `target_mod`)
    /// can be found afterwards.
    paths_old_before_move: Vec<AnyRsElement>,
    /// The targets of all references, recorded before the move so that they (or their copies
    /// in `target_mod`) can be found afterwards.
    targets_before_move: Vec<AnyRsQualifiedNamedElement>,
}

impl<'db> RsMoveCommonProcessor<'db> {
    pub fn new(
        db: &'db RoverDb,
        elements_to_move: Vec<ElementToMove>,
        target_mod: AnyRsMod,
    ) -> Result<RsMoveCommonProcessor<'db>, RsMoveError> {
        if elements_to_move.is_empty() {
            return Err(RsMoveError::NoItemsToMove);
        }
        let mut source_mods = Vec::new();
        for element in &elements_to_move {
            let source_mod = RsMoveUtil::containing_mod_strict(db, &element.element());
            if !source_mods.contains(&source_mod) {
                source_mods.push(source_mod);
            }
        }
        let Ok([Some(source_mod)]) = <[_; 1]>::try_from(source_mods) else {
            return Err(RsMoveError::MultipleSourceMods);
        };
        if target_mod == source_mod {
            return Err(RsMoveError::SameSourceAndTargetMod);
        }

        let psi_factory = RsPsiFactory::new();
        let path_helper = Rc::new(RsMovePathHelper::new(db, target_mod.clone()));
        let trait_methods_processor = RsMoveTraitMethodsProcessor::new(
            db,
            psi_factory,
            source_mod.clone(),
            target_mod.clone(),
            Rc::clone(&path_helper),
        );
        Ok(RsMoveCommonProcessor {
            db,
            elements_to_move,
            target_mod,
            psi_factory,
            code_fragment_factory: RsCodeFragmentFactory::new(db),
            source_mod,
            path_helper,
            conflicts_detector: None,
            trait_methods_processor,
            outside_references: Vec::new(),
            paths_old_before_move: Vec::new(),
            targets_before_move: Vec::new(),
        })
    }

    /// Finds the references to the moved elements, sorted by containing module and offset.
    ///
    /// Direct references refer to one of the moved elements. Indirect references refer to
    /// items inside moved modules through imports that remain in the source module
    /// (`use inner::func;` when moving `mod inner`).
    pub fn find_usages(&self) -> Vec<RsMoveUsageInfo> {
        let db = self.db;
        let mut usages: Vec<RsMoveUsageInfo> = self
            .find_direct_inside_references()
            .into_iter()
            .chain(self.find_indirect_inside_references())
            .filter_map(|reference| self.create_move_usage_info(reference))
            .collect();
        usages.sort_by_cached_key(|usage| {
            let element = usage.element();
            let crate_relative_path = element
                .containing_mod(db)
                .and_then(|mod_| mod_.crate_relative_path(db));
            (crate_relative_path, element.text_range().start())
        });
        usages
    }

    fn find_direct_inside_references(&self) -> Vec<Box<dyn RsReference>> {
        self.elements_to_move
            .iter()
            .flat_map(|element| {
                element
                    .element()
                    .search_references(self.db, Some(GlobalSearchScope::Project))
            })
            .collect()
    }

    fn find_indirect_inside_references(&self) -> Vec<Box<dyn RsReference>> {
        let db = self.db;
        moved_elements_shallow_descendants_of_type::<PsiNode<RsPath>>(
            db,
            &self.elements_to_move,
            false,
        )
        .into_iter()
        .filter_map(|path| {
            if path.ancestor_strict::<PsiNode<RsUseGroup>>(db).is_some() || path.path(db).is_some()
            {
                return None;
            }
            let reference = path.reference(db)?;
            let target = reference.resolve(db)?;
            let is_direct_reference = self.elements_to_move.iter().any(|element| match element {
                ElementToMove::ItemToMove(item) => item.node_key() == target.node_key(),
                ElementToMove::ModToMove(_) => false,
            });
            if is_direct_reference
                || !RsMoveUtil::is_inside_moved_elements(db, &target, &self.elements_to_move)
            {
                return None;
            }
            Some(reference as Box<dyn RsReference>)
        })
        .collect()
    }

    fn create_move_usage_info(&self, reference: Box<dyn RsReference>) -> Option<RsMoveUsageInfo> {
        let db = self.db;
        let element = reference.element();
        let target = reference.resolve(db)?;

        if let Some(mod_decl) = element.cast::<PsiNode<RsModDeclItem>>()
            && let Some(file) = target.cast::<RsFile>()
        {
            return Some(RsMoveUsageInfo::RsModDeclUsageInfo(
                RsModDeclUsageInfo::new(mod_decl, file),
            ));
        }
        if let Some(path) = element.cast::<PsiNode<RsPath>>()
            && let Some(target) = target.cast::<AnyRsQualifiedNamedElement>()
        {
            return Some(RsMoveUsageInfo::RsPathUsageInfo(RsPathUsageInfo::new(
                path, reference, target,
            )));
        }
        None
    }

    /// Creates the reference infos of all references and checks visibility conflicts. Returns
    /// `false` if the operation was cancelled.
    pub fn preprocess_usages(
        &mut self,
        usages: &mut [RsMoveUsageInfo],
        conflicts: &mut MultiMap<AnyRsElement, String>,
    ) -> bool {
        Cancelled::catch(AssertUnwindSafe(|| {
            self.paths_old_before_move.clear();
            self.targets_before_move.clear();
            self.outside_references = self.collect_outside_references();
            let inside_references = self.preprocess_inside_references(usages);
            self.trait_methods_processor
                .preprocess_outside_references(conflicts, &self.elements_to_move);
            self.trait_methods_processor
                .preprocess_inside_references(conflicts, &self.elements_to_move);

            let mut conflicts_detector = RsMoveConflictsDetector::new(
                self.db,
                self.elements_to_move.clone(),
                self.source_mod.clone(),
                self.target_mod.clone(),
            );
            conflicts_detector
                .detect_outside_references_visibility_problems(conflicts, &self.outside_references);
            conflicts_detector
                .detect_inside_references_visibility_problems(conflicts, &inside_references);
            conflicts_detector.check_impls(conflicts);
            self.conflicts_detector = Some(conflicts_detector);
        }))
        .is_ok()
    }

    /// Collects the references from the moved elements that have to be updated: absolute
    /// references (starting with `::`, `crate` or a crate name) to the source or the target
    /// crate, references starting with `super`, and references from the scope of the old module
    /// to its items or to items imported in it.
    fn collect_outside_references(&mut self) -> Vec<RsMoveReferenceInfo> {
        let db = self.db;
        let mut references = Vec::new();
        for path in
            moved_elements_deep_descendants_of_type::<PsiNode<RsPath>>(db, &self.elements_to_move)
        {
            if path
                .parent(db)
                .is_some_and(|parent| parent.kind() == SyntaxKind::VIS_RESTRICTION)
            {
                continue;
            }
            // A path inside a nested module of a moved element.
            if path.containing_mod(db).as_ref() != Some(&self.source_mod)
                && !RsMoveUtil::is_absolute(db, &path)
                && !RsMoveUtil::starts_with_super(db, &path)
            {
                continue;
            }
            if !RsMoveUtil::is_simple_path(db, &path) || !self.check_macro_call_path(&path) {
                continue;
            }
            // `use path1::{path2, path3}`
            if path.ancestor_strict::<PsiNode<RsUseGroup>>(db).is_some() {
                continue;
            }

            let Some(target) = path
                .reference(db)
                .and_then(|reference| reference.resolve(db))
                .and_then(|target| target.cast::<AnyRsQualifiedNamedElement>())
            else {
                continue;
            };
            // Relative references from child modules of a moved file are handled as inside
            // references.
            if RsMoveUtil::is_inside_moved_elements(db, &target, &self.elements_to_move) {
                continue;
            }
            if let Some(reference) = self.create_outside_reference_info(&path.into(), &target) {
                references.push(reference);
            }
        }

        for pat_ident in moved_elements_shallow_descendants_of_type::<PsiNode<RsPatIdent>>(
            db,
            &self.elements_to_move,
            true,
        ) {
            let Some(pat_binding) = pat_ident.syntax_node(db).pat_binding() else {
                continue;
            };
            let Some(target) = PsiNode::new(pat_binding)
                .reference(db)
                .and_then(|reference| reference.resolve(db))
                .and_then(|target| target.cast::<AnyRsQualifiedNamedElement>())
            else {
                continue;
            };
            if !matches!(
                target.kind(),
                SyntaxKind::STRUCT_ITEM | SyntaxKind::ENUM_VARIANT | SyntaxKind::CONSTANT
            ) {
                continue;
            }
            if let Some(reference) = self.create_outside_reference_info(&pat_ident.into(), &target)
            {
                references.push(reference);
            }
        }

        for reference in &references {
            self.paths_old_before_move
                .push(reference.path_old_original.clone());
            self.targets_before_move.push(reference.target.clone());
        }
        references
    }

    /// Paths to macros are only handled when the macro is in another crate.
    fn check_macro_call_path(&self, path: &PsiNode<RsPath>) -> bool {
        let db = self.db;
        if path
            .parent(db)
            .is_none_or(|parent| parent.kind() != SyntaxKind::MACRO_CALL)
        {
            return true;
        }
        let Some(target) = path
            .reference(db)
            .and_then(|reference| reference.resolve(db))
            .and_then(|target| target.cast::<AnyRsMacroDefinitionBase>())
        else {
            return false;
        };
        target.containing_crate(db) != self.source_mod.containing_crate(db)
    }

    fn create_outside_reference_info(
        &self,
        path_original: &AnyRsElement,
        target: &AnyRsQualifiedNamedElement,
    ) -> Option<RsMoveReferenceInfo> {
        let db = self.db;
        let code_fragment_factory = &self.code_fragment_factory;
        let target_mod_element = AnyRsElement::from(self.target_mod.clone());
        let path =
            RsMoveUtil::convert_from_path_original(db, path_original, code_fragment_factory)?;
        let path_in_source_mod = path.containing_mod(db).as_ref() == Some(&self.source_mod);

        // After the move both `path` and its target belong to `target_mod`, so the target can
        // be referred to just by its name.
        if path_in_source_mod
            && RsMoveUtil::containing_mod_strict(db, target).as_ref() == Some(&self.target_mod)
            && let Some(path_new) = target
                .name(db)
                .and_then(|name| RsMoveUtil::to_rs_path_rs_psi_factory(&name, &self.psi_factory))
        {
            return Some(RsMoveReferenceInfo::new(
                path,
                path_original.clone(),
                Some(path_new.clone()),
                Some(path_new),
                target.clone(),
                true,
            ));
        }

        if RsMoveUtil::is_absolute(db, &path) {
            // Moving from a binary crate to a library crate changes `library_crate::...` to
            // `crate::...`, moving from one library crate to another changes `crate::...` to
            // `first_library::...`.
            let base_path_target = path
                .base_path(db)
                .reference(db)
                .and_then(|reference| reference.resolve(db))
                .and_then(|target| target.cast::<AnyRsMod>());
            if let Some(base_path_target) = base_path_target {
                let crate_root = base_path_target.crate_root(db);
                if crate_root != self.source_mod.crate_root(db)
                    && crate_root != self.target_mod.crate_root(db)
                {
                    return None;
                }
            }

            // Some paths (e.g. `base64::decode`) don't resolve here although they will after
            // the move, hence the check above.
            let path_new = RsMoveUtil::to_rs_path_rs_code_fragment_factory(
                &RsMoveUtil::text_normalized(db, &path),
                code_fragment_factory,
                &target_mod_element,
            );
            if path_new.is_some_and(|path_new| {
                RsMoveUtil::resolves_to_and_accessible(db, &path_new, target)
            }) {
                return None;
            }
        }

        let path_new_fallback = if path_in_source_mod {
            // After the move `path` belongs to `target_mod`.
            target
                .qualified_name_relative_to(db, &self.target_mod)
                .and_then(|text| {
                    RsMoveUtil::to_rs_path_rs_code_fragment_factory(
                        &text,
                        code_fragment_factory,
                        &target_mod_element,
                    )
                })
        } else {
            target
                .qualified_name_in_crate(db, &self.target_mod)
                .and_then(|text| self.to_rs_path_in_target_mod(&text))
        };
        let path_new_accessible = RsImportHelper::find_path(db, &self.target_mod, target)
            .and_then(|text| self.to_rs_path_in_target_mod(&text));

        Some(RsMoveReferenceInfo::new(
            path,
            path_original.clone(),
            path_new_accessible,
            path_new_fallback,
            target.clone(),
            false,
        ))
    }

    fn to_rs_path_in_target_mod(&self, text: &str) -> Option<PsiNode<RsPath>> {
        RsMoveUtil::to_rs_path_in_empty_tmp_mod(
            text,
            &self.code_fragment_factory,
            &self.psi_factory,
            &self.target_mod,
        )
    }

    /// Also processes self references.
    fn preprocess_inside_references(
        &mut self,
        usages: &mut [RsMoveUsageInfo],
    ) -> Vec<RsMoveReferenceInfo> {
        let mut original_references = Vec::new();
        for usage in usages.iter_mut() {
            let RsMoveUsageInfo::RsPathUsageInfo(usage) = usage else {
                continue;
            };
            let Some(reference_info) =
                self.create_inside_reference_info(&usage.element, &usage.target)
            else {
                usage.reference_info = None;
                continue;
            };
            let reference_info = match self.convert_to_full_reference(&reference_info) {
                Some(full_reference) => {
                    original_references.push(reference_info);
                    full_reference
                }
                None => {
                    original_references.push(reference_info.clone());
                    reference_info
                }
            };
            self.paths_old_before_move
                .push(reference_info.path_old_original.clone());
            self.targets_before_move.push(reference_info.target.clone());
            usage.reference_info = Some(reference_info);
        }
        original_references
    }

    fn create_inside_reference_info(
        &self,
        path_original: &PsiNode<RsPath>,
        target: &AnyRsQualifiedNamedElement,
    ) -> Option<RsMoveReferenceInfo> {
        let db = self.db;
        let code_fragment_factory = &self.code_fragment_factory;
        let target_mod_element = AnyRsElement::from(self.target_mod.clone());
        let path_old_original = AnyRsElement::from(path_original.clone());
        let path =
            RsMoveUtil::convert_from_path_original(db, &path_old_original, code_fragment_factory)?;

        let is_self_reference =
            RsMoveUtil::is_inside_moved_elements(db, path_original, &self.elements_to_move);
        if is_self_reference && path.containing_mod(db).as_ref() == Some(&self.source_mod) {
            if RsMoveUtil::containing_mod_strict(db, target).as_ref() == Some(&self.source_mod) {
                // An inside reference to a moved item: after the move the path is in
                // `target_mod`, so the item can be referred to just by its name.
                let path_new = target.name(db).and_then(|name| {
                    RsMoveUtil::to_rs_path_rs_code_fragment_factory(
                        &name,
                        code_fragment_factory,
                        &target_mod_element,
                    )
                });
                if let Some(path_new) = path_new {
                    return Some(RsMoveReferenceInfo::new(
                        path,
                        path_old_original,
                        Some(path_new.clone()),
                        Some(path_new),
                        target.clone(),
                        false,
                    ));
                }
            } else if let Some(path_old_absolute) = RsImportHelper::find_path(db, &path, target)
                && let Some(source_mod_path) = self.source_mod.crate_relative_path(db)
                && let Some(path_relative_to_source_mod) =
                    path_old_absolute.strip_prefix(&format!("crate{source_mod_path}::"))
            {
                let path_new = RsMoveUtil::to_rs_path_rs_code_fragment_factory(
                    path_relative_to_source_mod,
                    code_fragment_factory,
                    &target_mod_element,
                );
                return Some(RsMoveReferenceInfo::new(
                    path,
                    path_old_original,
                    path_new.clone(),
                    path_new,
                    target.clone(),
                    false,
                ));
            }
        }

        let path_element = AnyRsElement::from(path.clone());
        let path_new_accessible = self.path_helper.find_path_after_move(&path_element, target);
        let path_new_fallback = (|| {
            let target_mod_path = self
                .target_mod
                .qualified_name_relative_to(db, &path.containing_mod(db)?)?;
            let target_name = target.name(db)?;
            let context = path
                .context(db)
                .and_then(AnyRsElement::from_psi_node)
                .unwrap_or_else(|| path_element.clone());
            RsMoveUtil::to_rs_path_rs_code_fragment_factory(
                &format!("{target_mod_path}::{target_name}"),
                code_fragment_factory,
                &context,
            )
        })();
        Some(RsMoveReferenceInfo::new(
            path,
            path_old_original,
            path_new_accessible,
            path_new_fallback,
            target.clone(),
            false,
        ))
    }

    /// Converts a reference to a moved module into a reference to the item it is a prefix of
    /// (`mod1::mod2` in `mod1::mod2::mod3::Struct::<T>::func::<R>()` gives
    /// `mod1::mod2::mod3::Struct`), so that references to items are processed rather than
    /// references to modules.
    fn convert_to_full_reference(
        &self,
        reference: &RsMoveReferenceInfo,
    ) -> Option<RsMoveReferenceInfo> {
        // `mod1::mod2::mod3::Struct::<T>::func::<R>();`
        //  ^~~~~~~~~^ reference.path_old
        //  ^~~~~~~~~~~~~~~~~~~~~~~~~~~~^ path_old_original
        //  ^~~~~~~~~~~~~~~~~~~~~~~^ path_old
        //
        // `use mod1::mod2::mod3;`
        //      ^~~~~~~~~^ reference.path_old
        //      ^~~~~~~~~~~~~~~^ path_old_original == path_old
        let db = self.db;
        let code_fragment_factory = &self.code_fragment_factory;
        if RsMoveUtil::is_simple_path(db, &reference.path_old)
            || reference.is_inside_use_directive(db)
        {
            return None;
        }
        let path_old_original = reference
            .path_old_original
            .ancestors(db)
            .map_while(|ancestor| ancestor.cast::<RsPath>())
            .find(|path| RsMoveUtil::is_simple_path(db, path))?;
        let path_old = RsMoveUtil::convert_from_path_original(
            db,
            &path_old_original.clone().into(),
            code_fragment_factory,
        )?;
        let path_old_text = RsMoveUtil::text_normalized(db, &path_old);
        let reference_path_old_text = RsMoveUtil::text_normalized(db, &reference.path_old);
        if !path_old_text.starts_with(&reference_path_old_text) {
            tracing::error!(
                "Expected '{}' to start with '{}'",
                path_old.text(db),
                reference.path_old.text(db)
            );
            return None;
        }

        let target = path_old
            .reference(db)
            .and_then(|reference| reference.resolve(db))
            .and_then(|target| target.cast::<AnyRsQualifiedNamedElement>())?;

        let convert_path_to_full = |path: &PsiNode<RsPath>| {
            let path_full_text = path_old_text.replacen(
                &reference_path_old_text,
                &RsMoveUtil::text_normalized(db, path),
                1,
            );
            RsMoveUtil::to_rs_path_rs_code_fragment_factory(
                &path_full_text,
                code_fragment_factory,
                &path.clone().into(),
            )
        };
        let path_new_accessible = reference
            .path_new_accessible
            .as_ref()
            .and_then(convert_path_to_full);
        let path_new_fallback = reference
            .path_new_fallback
            .as_ref()
            .and_then(convert_path_to_full);

        Some(RsMoveReferenceInfo::new(
            path_old,
            path_old_original.into(),
            path_new_accessible,
            path_new_fallback,
            target,
            false,
        ))
    }

    /// Moves the elements with `move_elements`, which returns the moved elements and the files
    /// moved along with them, and updates all references.
    ///
    /// The pending edits of `transaction` are committed whenever the following steps need the
    /// edited code; the nodes recorded before (the references, their targets and the moved
    /// elements) are then found again in the edited files.
    pub fn perform_refactoring(
        &mut self,
        usages: &mut [RsMoveUsageInfo],
        transaction: &mut PsiTransaction,
        move_elements: impl FnOnce(
            &RsMoveCommonProcessor<'db>,
            &mut PsiTransaction,
        ) -> Result<MovedElements, PsiTransactionError>,
    ) -> Result<(), PsiTransactionError> {
        let db = self.db;
        let vis_restriction_edits =
            self.update_outside_references_in_vis_restrictions(transaction)?;

        let elements_before_move = self.elements_to_move.clone();
        let texts_before_move = FileTexts::take(
            db,
            file_ids(
                elements_before_move
                    .iter()
                    .map(|element| element.element().psi())
                    .chain([self.source_mod.psi(), self.target_mod.psi()])
                    .chain(self.paths_old_before_move.iter().map(PsiElement::psi))
                    .chain(self.targets_before_move.iter().map(PsiElement::psi)),
            ),
        );
        let MovedElements {
            elements: elements_after_move,
            moved_files,
        } = move_elements(self, transaction)?;
        let texts_of_moved_elements = FileTexts::take(
            db,
            file_ids(
                elements_after_move
                    .iter()
                    .map(|element| element.element().psi()),
            ),
        );
        commit_pending_edits(db, transaction)?;
        let elements_after_move =
            relocate_elements_to_move(db, &texts_of_moved_elements, &elements_after_move);

        let relocator = MoveRelocator::new(
            db,
            texts_before_move,
            &elements_before_move,
            &elements_after_move,
            &moved_files,
        );
        self.elements_to_move = elements_after_move;
        if let Some(source_mod) = relocate(db, &relocator, &self.source_mod) {
            self.source_mod = source_mod;
        }
        if let Some(target_mod) = relocate(db, &relocator, &self.target_mod) {
            self.target_mod = target_mod;
        }
        let path_mapping = self.create_mapping(&relocator, &self.paths_old_before_move);
        let target_mapping = self.create_mapping(&relocator, &self.targets_before_move);
        let texts_after_move = FileTexts::take(
            db,
            file_ids(
                self.elements_to_move
                    .iter()
                    .map(|element| element.element().psi())
                    .chain([self.source_mod.psi(), self.target_mod.psi()])
                    .chain(path_mapping.values().map(PsiElement::psi))
                    .chain(target_mapping.values().map(PsiElement::psi)),
            ),
        );
        self.apply_vis_restriction_edits_after_move(
            &relocator,
            vis_restriction_edits,
            transaction,
        )?;

        let mut retarget_references_processor = RsMoveRetargetReferencesProcessor::new(
            db,
            self.source_mod.clone(),
            self.target_mod.clone(),
        );
        self.restore_outside_reference_infos_after_move(&path_mapping, &target_mapping);
        self.retarget_references(
            &mut retarget_references_processor,
            &self.outside_references,
            transaction,
        )?;

        commit_pending_edits(db, transaction)?;
        self.elements_to_move =
            relocate_elements_to_move(db, &texts_after_move, &self.elements_to_move);
        self.trait_methods_processor
            .add_trait_imports_for_outside_references(&self.elements_to_move, transaction)?;
        self.trait_methods_processor
            .add_trait_imports_for_inside_references(transaction)?;

        commit_pending_edits(db, transaction)?;
        let path_mapping = relocate_mapping(db, &texts_after_move, path_mapping);
        let target_mapping = relocate_mapping(db, &texts_after_move, target_mapping);
        let mut path_usages: Vec<&mut RsPathUsageInfo> = usages
            .iter_mut()
            .filter_map(|usage| match usage {
                RsMoveUsageInfo::RsPathUsageInfo(usage) if usage.reference_info.is_some() => {
                    Some(usage)
                }
                _ => None,
            })
            .collect();
        let mut inside_references: Vec<RsMoveReferenceInfo> = path_usages
            .iter()
            .filter_map(|usage| usage.reference_info.clone())
            .collect();
        self.update_inside_reference_infos_if_needed(
            &mut inside_references,
            &path_mapping,
            &target_mapping,
        );
        for (usage, reference) in path_usages.iter_mut().zip(&inside_references) {
            usage.reference_info = Some(reference.clone());
        }
        self.retarget_references(
            &mut retarget_references_processor,
            &inside_references,
            transaction,
        )?;
        retarget_references_processor.optimize_imports(transaction)
    }

    /// Replaces the paths in `use` directives first and commits them, so that the other paths
    /// are checked for still resolving to their targets with the updated imports.
    fn retarget_references(
        &self,
        processor: &mut RsMoveRetargetReferencesProcessor<'db>,
        references: &[RsMoveReferenceInfo],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        let db = self.db;
        let (directly, mut other): (Vec<_>, Vec<_>) =
            references.iter().cloned().partition(|reference| {
                reference.is_inside_use_directive(db) || reference.force_replace_directly
            });
        processor.retarget_references(&directly, transaction)?;
        if directly.is_empty() || other.is_empty() {
            return processor.retarget_references(&other, transaction);
        }

        let texts =
            FileTexts::take(
                db,
                file_ids(other.iter().flat_map(|reference| {
                    [reference.path_old_original.psi(), reference.target.psi()]
                })),
            );
        commit_pending_edits(db, transaction)?;
        for reference in &mut other {
            if let Some(path_old_original) = texts
                .relocate(db, &reference.path_old_original.psi())
                .and_then(AnyRsElement::from_psi_node)
            {
                if let Some(path_old) = RsMoveUtil::convert_from_path_original(
                    db,
                    &path_old_original,
                    &self.code_fragment_factory,
                ) {
                    reference.path_old = path_old;
                }
                reference.path_old_original = path_old_original;
            }
            if let Some(target) = texts
                .relocate(db, &reference.target.psi())
                .and_then(AnyRsQualifiedNamedElement::from_psi_node)
            {
                reference.target = target;
            }
        }
        processor.retarget_references(&other, transaction)
    }

    /// Updates the `pub(in path)` visibility restrictions in the moved elements. The edits of
    /// restrictions in the file of `source_mod` are returned to be applied to the copies of
    /// the restrictions after the move, the others are added to `transaction`.
    fn update_outside_references_in_vis_restrictions(
        &self,
        transaction: &mut PsiTransaction,
    ) -> Result<Vec<VisRestrictionEdit>, PsiTransactionError> {
        let db = self.db;
        let source_tree = self.source_mod.tree_id();
        let mut editors: IndexMap<TreeId, SyntaxEditor, FxBuildHasher> = IndexMap::default();
        let mut deferred_edits = Vec::new();
        for vis_restriction in moved_elements_deep_descendants_of_type::<PsiNode<RsVisRestriction>>(
            db,
            &self.elements_to_move,
        ) {
            if vis_restriction.tree_id() == source_tree {
                let mut editor = SyntaxEditor::new(vis_restriction.syntax(db));
                vis_restriction.update_scope_if_necessary(
                    db,
                    &mut editor,
                    &self.psi_factory,
                    &self.target_mod,
                );
                let edit = editor.finish()?.text_edit;
                if !edit.is_empty() {
                    deferred_edits.push(VisRestrictionEdit {
                        text: vis_restriction.text(db),
                        vis_restriction,
                        edit,
                    });
                }
            } else {
                let editor = editors
                    .entry(vis_restriction.tree_id())
                    .or_insert_with(|| SyntaxEditor::new(vis_restriction.syntax(db)));
                vis_restriction.update_scope_if_necessary(
                    db,
                    editor,
                    &self.psi_factory,
                    &self.target_mod,
                );
            }
        }
        for editor in editors.into_values() {
            transaction.add_syntax_edit(editor)?;
        }
        Ok(deferred_edits)
    }

    fn apply_vis_restriction_edits_after_move(
        &self,
        relocator: &MoveRelocator,
        edits: Vec<VisRestrictionEdit>,
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        let db = self.db;
        for VisRestrictionEdit {
            vis_restriction,
            text,
            edit,
        } in edits
        {
            // The restriction has already been changed while moving, e.g. by
            // `update_moved_item_visibility`.
            let Some(copy) = relocator.relocate(db, &vis_restriction.psi()) else {
                continue;
            };
            let Some(file_id) = copy.file_id() else {
                continue;
            };
            if copy.text(db) != text {
                continue;
            }
            let old_range = vis_restriction.text_range();
            let new_start = copy.text_range().start();
            let indels: Option<Vec<Indel>> = edit
                .iter()
                .map(|indel| {
                    let range = indel.delete.relative_to(old_range)?;
                    Some(Indel::replace(range + new_start, indel.insert.clone()))
                })
                .collect();
            let Some(indels) = indels else {
                tracing::error!(
                    "Edit of visibility restriction '{text}' is outside of the restriction"
                );
                continue;
            };
            transaction.add_file_edit(file_id, TextEdit::from_indels(indels)?)?;
        }
        Ok(())
    }

    /// Points the outside references at the copies of their old paths in the moved elements,
    /// and at their targets in the edited files.
    fn restore_outside_reference_infos_after_move(
        &mut self,
        path_mapping: &FxHashMap<AnyRsElement, AnyRsElement>,
        target_mapping: &FxHashMap<AnyRsQualifiedNamedElement, AnyRsQualifiedNamedElement>,
    ) {
        let mut references = std::mem::take(&mut self.outside_references);
        for reference in &mut references {
            self.restore_path_old_after_move(reference, path_mapping);
            if let Some(target) = target_mapping.get(&reference.target) {
                reference.target = target.clone();
            }
        }
        self.outside_references = references;
    }

    /// Points the inside references at the copies of their targets in the moved elements, and
    /// self references at the copies of their old paths.
    fn update_inside_reference_infos_if_needed(
        &self,
        references: &mut [RsMoveReferenceInfo],
        path_mapping: &FxHashMap<AnyRsElement, AnyRsElement>,
        target_mapping: &FxHashMap<AnyRsQualifiedNamedElement, AnyRsQualifiedNamedElement>,
    ) {
        let db = self.db;
        for reference in references {
            self.restore_path_old_after_move(reference, path_mapping);
            match target_mapping.get(&reference.target) {
                Some(target) => reference.target = target.clone(),
                None => tracing::error!(
                    "Can't restore target {:?} for reference '{}' after move",
                    reference.target,
                    reference.path_old_original.text(db)
                ),
            }
        }
    }

    /// Maps the elements of `elements_before_move` to the corresponding elements after the
    /// move: their copies among the descendants of the moved elements, or the same elements in
    /// the edited files.
    fn create_mapping<T: FromPsiNode + PsiElement + Clone + Eq + Hash>(
        &self,
        relocator: &MoveRelocator,
        elements_before_move: &[T],
    ) -> FxHashMap<T, T> {
        elements_before_move
            .iter()
            .filter_map(|element| Some((element.clone(), relocate(self.db, relocator, element)?)))
            .collect()
    }

    fn restore_path_old_after_move(
        &self,
        reference: &mut RsMoveReferenceInfo,
        path_mapping: &FxHashMap<AnyRsElement, AnyRsElement>,
    ) {
        let Some(path_old_original) = path_mapping.get(&reference.path_old_original) else {
            return;
        };
        reference.path_old_original = path_old_original.clone();
        if let Some(path_old) = RsMoveUtil::convert_from_path_original(
            self.db,
            path_old_original,
            &self.code_fragment_factory,
        ) {
            reference.path_old = path_old;
        }
    }

    /// Makes `item` public if references to it would become inaccessible, and updates its
    /// `pub(in path)` visibility restriction.
    pub fn update_moved_item_visibility(
        &self,
        item: &AnyRsItemElement,
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        let db = self.db;
        match item.visibility(db) {
            RsVisibility::Private => {
                let item_element = AnyRsElement::from(item.clone());
                let should_make_public = self
                    .conflicts_detector
                    .as_ref()
                    .is_some_and(|detector| detector.items_to_make_public.contains(&item_element));
                if !should_make_public {
                    return Ok(());
                }
                if !is_name_identifier_owner(item) {
                    tracing::error!("Unexpected item to make public: {item:?}");
                    return Ok(());
                }
                let item_name =
                    AnyRsNamedElement::from_psi_node(item.psi()).and_then(|named| named.name(db));
                let Some(fix) = MakePublicFix::create_if_compatible(
                    db,
                    &item.psi(),
                    item_name.as_deref(),
                    false,
                ) else {
                    return Ok(());
                };
                let mut ctx = ActionContext::new(db);
                LocalQuickFix::apply(&fix, &mut ctx);
                let edit = ctx.finish()?;
                for (file_id, text_edit) in edit.text_edits {
                    transaction.add_file_edit(file_id, text_edit)?;
                }
                for file_system_edit in edit.file_system_edits {
                    transaction.add_file_system_edit(file_system_edit);
                }
            }
            RsVisibility::Restricted(_) => {
                if let Some(vis_restriction) = item.vis(db).and_then(|vis| vis.vis_restriction(db))
                {
                    let mut editor = SyntaxEditor::new(vis_restriction.syntax(db));
                    vis_restriction.update_scope_if_necessary(
                        db,
                        &mut editor,
                        &self.psi_factory,
                        &self.target_mod,
                    );
                    transaction.add_syntax_edit(editor)?;
                }
            }
            RsVisibility::Public => {}
        }
        Ok(())
    }
}

fn is_name_identifier_owner(item: &AnyRsItemElement) -> bool {
    !matches!(
        item,
        AnyRsItemElement::ForeignModItem(_)
            | AnyRsItemElement::ImplItem(_)
            | AnyRsItemElement::UseItem(_)
    )
}

/// An edit of a `pub(in path)` visibility restriction in the file of the source module, applied
/// to the copy of the restriction after the move.
struct VisRestrictionEdit {
    vis_restriction: PsiNode<RsVisRestriction>,
    text: String,
    edit: TextEdit,
}

fn commit_pending_edits(
    db: &RoverDb,
    transaction: &mut PsiTransaction,
) -> Result<(), PsiTransactionError> {
    if transaction.has_pending_edits() {
        transaction.commit_to_db(db)?;
    }
    Ok(())
}

fn file_ids(nodes: impl Iterator<Item = PsiNode<RsNode>>) -> FxHashSet<FileId> {
    nodes.filter_map(|node| node.file_id()).collect()
}

fn relocate<T: FromPsiNode + PsiElement>(
    db: &RoverDb,
    relocator: &MoveRelocator,
    element: &T,
) -> Option<T> {
    relocator
        .relocate(db, &element.psi())
        .and_then(T::from_psi_node)
}

fn relocate_elements_to_move(
    db: &RoverDb,
    texts: &FileTexts,
    elements: &[ElementToMove],
) -> Vec<ElementToMove> {
    elements
        .iter()
        .map(|element| {
            let relocated = texts.relocate(db, &element.element().psi());
            let relocated = match element {
                ElementToMove::ItemToMove(_) => relocated
                    .and_then(AnyRsItemElement::from_psi_node)
                    .map(ElementToMove::ItemToMove),
                ElementToMove::ModToMove(_) => relocated
                    .and_then(AnyRsMod::from_psi_node)
                    .map(ElementToMove::ModToMove),
            };
            relocated.unwrap_or_else(|| element.clone())
        })
        .collect()
}

fn relocate_mapping<T: FromPsiNode + PsiElement + Eq + Hash>(
    db: &RoverDb,
    texts: &FileTexts,
    mapping: FxHashMap<T, T>,
) -> FxHashMap<T, T> {
    mapping
        .into_iter()
        .filter_map(|(old, new)| {
            let relocated = texts.relocate(db, &new.psi()).and_then(T::from_psi_node)?;
            Some((old, relocated))
        })
        .collect()
}

fn find_node(
    db: &RoverDb,
    file_id: FileId,
    raw_kind: RawSyntaxKind,
    range: TextRange,
) -> Option<PsiNode<RsNode>> {
    PsiNode::from_file_ptr(db, file_id, SyntaxNodePtr { raw_kind, range })
}

fn find_file_node(db: &RoverDb, file_id: FileId) -> Option<PsiNode<RsNode>> {
    let text = db.file_text(file_id)?;
    find_node(
        db,
        file_id,
        SyntaxKind::FILE.raw(),
        TextRange::up_to(TextSize::of(&text)),
    )
}

/// The result of moving the elements: the elements at their new places and the files moved
/// along with them, as pairs of their old and new ids.
pub struct MovedElements {
    pub elements: Vec<ElementToMove>,
    pub moved_files: Vec<(FileId, FileId)>,
}

/// Finds the nodes recorded before the move after it: nodes inside the moved elements in
/// their copies, other nodes in the edited versions of their files.
struct MoveRelocator {
    texts_before_move: FileTexts,
    copies: Vec<MovedElementCopy>,
    /// The changes of the files the moved items were moved from or to, outside of the items:
    /// the moved text is masked so that it does not hide the unchanged text around it.
    outside_copies: FxHashMap<FileId, (Arc<str>, OffsetMap)>,
}

/// A moved element and its copy after the move.
struct MovedElementCopy {
    old_file: FileId,
    old_range: TextRange,
    new_file: FileId,
    new_range: TextRange,
    offset_map: OffsetMap,
}

impl MoveRelocator {
    fn new(
        db: &RoverDb,
        texts_before_move: FileTexts,
        elements_before_move: &[ElementToMove],
        elements_after_move: &[ElementToMove],
        moved_files: &[(FileId, FileId)],
    ) -> MoveRelocator {
        let mut copies = Vec::new();
        if elements_before_move.len() == elements_after_move.len() {
            let mut before: Vec<AnyRsElement> = elements_before_move
                .iter()
                .map(ElementToMove::element)
                .collect();
            let mut after: Vec<AnyRsElement> = elements_after_move
                .iter()
                .map(ElementToMove::element)
                .collect();
            // Moved files keep their order, moved items are inserted in the order of their
            // offsets.
            if !before
                .iter()
                .all(|element| element.kind() == SyntaxKind::FILE)
            {
                let position = |element: &AnyRsElement| {
                    (element.tree_id().raw(), element.text_range().start())
                };
                before.sort_by_key(position);
                after.sort_by_key(position);
            }
            for (old, new) in before.iter().zip(&after) {
                if old.kind() != new.kind() {
                    tracing::error!("Moved element {old:?} doesn't match its copy {new:?}");
                    continue;
                }
                let (Some(old_file), Some(new_file)) =
                    (old.tree_id().file_id(), new.tree_id().file_id())
                else {
                    continue;
                };
                let old_range = old.text_range();
                let Some(old_text) = texts_before_move
                    .texts
                    .get(&old_file)
                    .and_then(|text| text.get(std::ops::Range::<usize>::from(old_range)))
                else {
                    continue;
                };
                copies.push(MovedElementCopy {
                    old_file,
                    old_range,
                    new_file,
                    new_range: new.text_range(),
                    offset_map: OffsetMap::new(old_text, &new.text(db)),
                });
            }
        } else {
            tracing::error!(
                "Expected {} moved elements, got {}",
                elements_before_move.len(),
                elements_after_move.len()
            );
        }
        for &(old_file, new_file) in moved_files {
            if copies.iter().any(|copy| copy.old_file == old_file) {
                continue;
            }
            let (Some(old_text), Some(new_text)) = (
                texts_before_move.texts.get(&old_file),
                db.file_text(new_file),
            ) else {
                continue;
            };
            copies.push(MovedElementCopy {
                old_file,
                old_range: TextRange::up_to(TextSize::of(old_text)),
                new_file,
                new_range: TextRange::up_to(TextSize::of(&new_text)),
                offset_map: OffsetMap::new(old_text, &new_text),
            });
        }
        let item_copies: Vec<&MovedElementCopy> = copies
            .iter()
            .filter(|copy| !moved_files.iter().any(|&(old, _)| old == copy.old_file))
            .collect();
        let mut outside_copies = FxHashMap::default();
        for &file_id in item_copies
            .iter()
            .flat_map(|copy| [&copy.old_file, &copy.new_file])
        {
            if outside_copies.contains_key(&file_id) {
                continue;
            }
            let (Some(old_text), Some(new_text)) =
                (texts_before_move.texts.get(&file_id), db.file_text(file_id))
            else {
                continue;
            };
            let old_ranges = item_copies
                .iter()
                .filter(|copy| copy.old_file == file_id)
                .map(|copy| copy.old_range);
            let new_ranges = item_copies
                .iter()
                .filter(|copy| copy.new_file == file_id)
                .map(|copy| copy.new_range);
            let old_masked = mask_ranges(old_text, old_ranges, '\u{1}');
            let new_masked = mask_ranges(&new_text, new_ranges, '\u{2}');
            let offset_map = OffsetMap::new(&old_masked, &new_masked);
            outside_copies.insert(file_id, (new_text, offset_map));
        }
        MoveRelocator {
            texts_before_move,
            copies,
            outside_copies,
        }
    }

    fn relocate(&self, db: &RoverDb, node: &PsiNode<RsNode>) -> Option<PsiNode<RsNode>> {
        let file_id = node.file_id()?;
        let range = node.text_range();
        let copy = self
            .copies
            .iter()
            .find(|copy| copy.old_file == file_id && copy.old_range.contains_range(range));
        let Some(copy) = copy else {
            return match self.outside_copies.get(&file_id) {
                Some((text, offset_map))
                    if node.kind() != SyntaxKind::FILE
                        && db.file_text(file_id).is_some_and(|it| it == *text) =>
                {
                    offset_map
                        .candidate_ranges(range)
                        .into_iter()
                        .find_map(|range| find_node(db, file_id, node.raw_kind(), range))
                }
                _ => self.texts_before_move.relocate(db, node),
            };
        };
        if node.kind() == SyntaxKind::FILE {
            return find_file_node(db, copy.new_file);
        }
        let relative_range = range - copy.old_range.start();
        copy.offset_map
            .candidate_ranges(relative_range)
            .into_iter()
            .find_map(|range| {
                find_node(
                    db,
                    copy.new_file,
                    node.raw_kind(),
                    range + copy.new_range.start(),
                )
            })
    }
}

/// `text` with the characters in `ranges` but line breaks replaced by `filler`, keeping their
/// lengths.
fn mask_ranges(text: &str, ranges: impl Iterator<Item = TextRange>, filler: char) -> String {
    let mut masked = text.to_owned().into_bytes();
    for range in ranges {
        let Some(part) = text.get(std::ops::Range::<usize>::from(range)) else {
            continue;
        };
        let start = usize::from(range.start());
        for (index, byte) in part.bytes().enumerate() {
            if byte != b'\n' {
                masked[start + index] = filler as u8;
            }
        }
    }
    String::from_utf8(masked).unwrap_or_else(|_| text.to_owned())
}

/// The texts of files at some point of the refactoring, to find nodes of that version again
/// after the files are edited.
struct FileTexts {
    texts: FxHashMap<FileId, Arc<str>>,
    offset_maps: RefCell<FxHashMap<FileId, CachedOffsetMap>>,
}

/// An offset map with the file text it maps to.
type CachedOffsetMap = (Arc<str>, Rc<OffsetMap>);

impl FileTexts {
    fn take(db: &RoverDb, files: impl IntoIterator<Item = FileId>) -> FileTexts {
        let texts = files
            .into_iter()
            .filter_map(|file_id| Some((file_id, db.file_text(file_id)?)))
            .collect();
        FileTexts {
            texts,
            offset_maps: RefCell::default(),
        }
    }

    /// The node of the current version of the file of `node` corresponding to `node`.
    fn relocate(&self, db: &RoverDb, node: &PsiNode<RsNode>) -> Option<PsiNode<RsNode>> {
        let file_id = node.file_id()?;
        if node.kind() == SyntaxKind::FILE {
            return find_file_node(db, file_id);
        }
        let old_text = self.texts.get(&file_id)?;
        let new_text = db.file_text(file_id)?;
        self.offset_map(file_id, old_text, new_text)
            .candidate_ranges(node.text_range())
            .into_iter()
            .find_map(|range| find_node(db, file_id, node.raw_kind(), range))
    }

    fn offset_map(&self, file_id: FileId, old_text: &str, new_text: Arc<str>) -> Rc<OffsetMap> {
        let mut offset_maps = self.offset_maps.borrow_mut();
        if let Some((text, offset_map)) = offset_maps.get(&file_id)
            && (Arc::ptr_eq(text, &new_text) || **text == *new_text)
        {
            return Rc::clone(offset_map);
        }
        let offset_map = Rc::new(OffsetMap::new(old_text, &new_text));
        offset_maps.insert(file_id, (new_text, Rc::clone(&offset_map)));
        offset_map
    }
}

/// The changed parts of an edited text, mapping the ranges of the old text to the new one.
#[derive(Debug, Default)]
struct OffsetMap {
    /// Sorted disjoint changed ranges of the old text with their replacements in the new text.
    hunks: Vec<(TextRange, TextRange)>,
}

impl OffsetMap {
    fn new(old: &str, new: &str) -> OffsetMap {
        if old == new {
            return OffsetMap::default();
        }
        let old_lines: Vec<&str> = old.split_inclusive('\n').collect();
        let new_lines: Vec<&str> = new.split_inclusive('\n').collect();
        let mut matches = Vec::new();
        match_lines(&old_lines, &new_lines, 0, 0, &mut matches);
        let old_starts = line_starts(&old_lines);
        let new_starts = line_starts(&new_lines);

        let mut hunks = Vec::new();
        let (mut old_line, mut new_line) = (0, 0);
        for (old_match, new_match) in matches
            .into_iter()
            .chain([(old_lines.len(), new_lines.len())])
        {
            if old_match > old_line || new_match > new_line {
                let old_range = TextRange::new(old_starts[old_line], old_starts[old_match]);
                let new_range = TextRange::new(new_starts[new_line], new_starts[new_match]);
                if let Some((old_hunk, new_hunk)) = narrow_hunk(old, new, old_range, new_range) {
                    refine_hunk(old, new, old_hunk, new_hunk, &mut hunks);
                }
            }
            old_line = old_match + 1;
            new_line = new_match + 1;
        }
        OffsetMap { hunks }
    }

    /// The offsets in the new text `offset` of the old text corresponds to: before and after
    /// the text inserted at `offset`, if any. `None` if `offset` is inside a changed range.
    fn map_offset(&self, offset: TextSize) -> Option<(TextSize, TextSize)> {
        let mut delta = 0i64;
        let mut inserted = TextSize::ZERO;
        for &(old, new) in &self.hunks {
            if old.start() < offset && offset < old.end() {
                return None;
            }
            if old.end() < offset || (old.end() == offset && old.start() < offset) {
                delta += i64::from(new.len().raw()) - i64::from(old.len().raw());
                continue;
            }
            if old.is_empty() && old.start() == offset {
                inserted = new.len();
            }
            break;
        }
        let before = TextSize::new(u32::try_from(i64::from(offset.raw()) + delta).ok()?);
        Some((before, before + inserted))
    }

    /// The ranges of the new text `range` of the old text can correspond to, the most likely
    /// first: text inserted at the bounds of `range` is first considered to be outside of it.
    fn candidate_ranges(&self, range: TextRange) -> Vec<TextRange> {
        let (Some((start_before, start_after)), Some((end_before, end_after))) =
            (self.map_offset(range.start()), self.map_offset(range.end()))
        else {
            return Vec::new();
        };
        let mut candidates = Vec::new();
        for (start, end) in [
            (start_after, end_before),
            (start_before, end_before),
            (start_after, end_after),
            (start_before, end_after),
        ] {
            if let Some(candidate) = TextRange::try_new(start, end)
                && !candidates.contains(&candidate)
            {
                candidates.push(candidate);
            }
        }
        candidates
    }
}

fn line_starts(lines: &[&str]) -> Vec<TextSize> {
    let mut starts = Vec::with_capacity(lines.len() + 1);
    let mut offset = TextSize::ZERO;
    starts.push(offset);
    for line in lines {
        offset += TextSize::of(line);
        starts.push(offset);
    }
    starts
}

/// Pushes to `matches` the pairs of indices of equal lines of `old` and `new` (offset by
/// `old_offset` and `new_offset`) found by patience diff: common prefixes and suffixes, and
/// increasing sequences of lines that are unique in both.
fn match_lines(
    old: &[&str],
    new: &[&str],
    old_offset: usize,
    new_offset: usize,
    matches: &mut Vec<(usize, usize)>,
) {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    matches.extend((0..prefix).map(|i| (old_offset + i, new_offset + i)));
    let (old, new) = (&old[prefix..], &new[prefix..]);
    let (old_offset, new_offset) = (old_offset + prefix, new_offset + prefix);
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (old, new) = (&old[..old.len() - suffix], &new[..new.len() - suffix]);

    let anchors = unique_common_lines(old, new);
    if !anchors.is_empty() {
        let (mut old_start, mut new_start) = (0, 0);
        for &(i, j) in &anchors {
            match_lines(
                &old[old_start..i],
                &new[new_start..j],
                old_offset + old_start,
                new_offset + new_start,
                matches,
            );
            matches.push((old_offset + i, new_offset + j));
            (old_start, new_start) = (i + 1, j + 1);
        }
        match_lines(
            &old[old_start..],
            &new[new_start..],
            old_offset + old_start,
            new_offset + new_start,
            matches,
        );
    }

    let (old_end, new_end) = (old_offset + old.len(), new_offset + new.len());
    matches.extend((0..suffix).map(|i| (old_end + i, new_end + i)));
}

/// The longest increasing sequence of pairs of indices of lines that occur exactly once in
/// both `old` and `new`.
fn unique_common_lines(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    // The number of occurrences in `old` and in `new`, and the index of the first one in `old`.
    let mut occurrences: FxHashMap<&str, (usize, usize, usize)> = FxHashMap::default();
    for (i, &line) in old.iter().enumerate() {
        occurrences.entry(line).or_insert((0, 0, i)).0 += 1;
    }
    let mut candidates = Vec::new();
    for (j, &line) in new.iter().enumerate() {
        if let Some(entry) = occurrences.get_mut(line) {
            entry.1 += 1;
            candidates.push((line, j));
        }
    }
    let mut pairs: Vec<(usize, usize)> = candidates
        .into_iter()
        .filter_map(|(line, j)| match occurrences[line] {
            (1, 1, i) => Some((i, j)),
            _ => None,
        })
        .collect();
    pairs.sort_unstable();
    longest_increasing_subsequence(&pairs)
}

/// The longest subsequence of `pairs` (sorted by their first elements) whose second elements
/// increase.
fn longest_increasing_subsequence(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    // `tails[k]` is the index of the pair ending the best subsequence of length `k + 1`.
    let mut tails: Vec<usize> = Vec::new();
    let mut previous: Vec<Option<usize>> = vec![None; pairs.len()];
    for (index, &(_, j)) in pairs.iter().enumerate() {
        let position = tails.partition_point(|&tail| pairs[tail].1 < j);
        previous[index] = position.checked_sub(1).map(|it| tails[it]);
        if position == tails.len() {
            tails.push(index);
        } else {
            tails[position] = index;
        }
    }
    let mut result = Vec::with_capacity(tails.len());
    let mut current = tails.last().copied();
    while let Some(index) = current {
        result.push(pairs[index]);
        current = previous[index];
    }
    result.reverse();
    result
}

/// Shrinks a changed range of lines to the characters that differ.
fn narrow_hunk(
    old: &str,
    new: &str,
    old_range: TextRange,
    new_range: TextRange,
) -> Option<(TextRange, TextRange)> {
    let old_part = old_range.substring(old);
    let new_part = new_range.substring(new);
    let prefix = old_part
        .char_indices()
        .zip(new_part.chars())
        .find(|((_, a), b)| a != b)
        .map_or(old_part.len().min(new_part.len()), |((index, _), _)| index);
    let suffix: usize = old_part[prefix..]
        .chars()
        .rev()
        .zip(new_part[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let prefix = TextSize::try_from(prefix).ok()?;
    let suffix = TextSize::try_from(suffix).ok()?;
    let old_hunk = TextRange::new(old_range.start() + prefix, old_range.end() - suffix);
    let new_hunk = TextRange::new(new_range.start() + prefix, new_range.end() - suffix);
    (!old_hunk.is_empty() || !new_hunk.is_empty()).then_some((old_hunk, new_hunk))
}

/// The largest product of the token counts of a changed range that is diffed token by token.
const MAX_REFINED_HUNK: usize = 1 << 20;

/// Pushes to `hunks` the changed ranges of a hunk spanning several lines, split at the tokens
/// the two sides have in common, so that a line inserted before an edited line does not hide
/// the unchanged text between them.
fn refine_hunk(
    old: &str,
    new: &str,
    old_range: TextRange,
    new_range: TextRange,
    hunks: &mut Vec<(TextRange, TextRange)>,
) {
    let old_part = old_range.substring(old);
    let new_part = new_range.substring(new);
    if !old_part.contains('\n') && !new_part.contains('\n') {
        hunks.push((old_range, new_range));
        return;
    }
    let old_tokens = diff_tokens(old_part);
    let new_tokens = diff_tokens(new_part);
    let (n, m) = (old_tokens.len(), new_tokens.len());
    if n.saturating_mul(m) > MAX_REFINED_HUNK {
        hunks.push((old_range, new_range));
        return;
    }
    // `lcs[i][j]`: the length of the longest common subsequence of the token suffixes.
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if old_tokens[i].1 == new_tokens[j].1 {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let token_start = |tokens: &[(TextSize, &str)], index: usize, range: TextRange| {
        tokens
            .get(index)
            .map_or(range.end(), |it| range.start() + it.0)
    };
    let (mut i, mut j) = (0, 0);
    let (mut old_start, mut new_start) = (0, 0);
    loop {
        let matched = i < n && j < m && old_tokens[i].1 == new_tokens[j].1;
        if matched || (i == n && j == m) {
            if old_start < i || new_start < j {
                hunks.push((
                    TextRange::new(
                        token_start(&old_tokens, old_start, old_range),
                        token_start(&old_tokens, i, old_range),
                    ),
                    TextRange::new(
                        token_start(&new_tokens, new_start, new_range),
                        token_start(&new_tokens, j, new_range),
                    ),
                ));
            }
            if !matched {
                break;
            }
            i += 1;
            j += 1;
            (old_start, new_start) = (i, j);
        } else if j == m || (i < n && lcs[i + 1][j] >= lcs[i][j + 1]) {
            i += 1;
        } else {
            j += 1;
        }
    }
}

/// Splits `text` into identifiers, runs of whitespace and single other characters, with
/// their offsets.
fn diff_tokens(text: &str) -> Vec<(TextSize, &str)> {
    let class = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            0
        } else if c.is_whitespace() {
            1
        } else {
            2
        }
    };
    let mut tokens = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let kind = class(c);
        let mut end = start + c.len_utf8();
        if kind != 2 {
            while let Some(&(index, next)) = chars.peek()
                && class(next) == kind
            {
                end = index + next.len_utf8();
                chars.next();
            }
        }
        tokens.push((TextSize::new(start as u32), &text[start..end]));
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map_range(old: &str, new: &str, start: u32, end: u32) -> Vec<String> {
        OffsetMap::new(old, new)
            .candidate_ranges(TextRange::new(TextSize::new(start), TextSize::new(end)))
            .into_iter()
            .map(|range| range.substring(new).to_owned())
            .collect()
    }

    #[test]
    fn unchanged_text() {
        assert_eq!(map_range("fn foo() {}\n", "fn foo() {}\n", 3, 6), ["foo"]);
    }

    #[test]
    fn deleted_lines_before_range() {
        let old = "fn a() {}\nfn b() {}\nfn c() { b(); }\n";
        let new = "fn a() {}\nfn c() { b(); }\n";
        let start = old.find("b();").unwrap() as u32;
        assert_eq!(map_range(old, new, start, start + 1), ["b"]);
    }

    #[test]
    fn range_inside_changed_text() {
        let old = "fn a() { foo::bar(); }\n";
        let new = "fn a() { baz::qux(); }\n";
        assert!(map_range(old, new, 9, 12).is_empty());
    }

    #[test]
    fn text_inserted_at_start_of_range() {
        let old = "fn foo() {}\n";
        let new = "pub fn foo() {}\n";
        assert_eq!(
            map_range(old, new, 0, 11),
            ["fn foo() {}", "pub fn foo() {}"]
        );
    }

    #[test]
    fn changes_around_range() {
        let old = "use a::b;\n\nfn x() { b(); c(); }\nfn y() {}\n";
        let new = "use a::b;\nuse a::c;\n\nfn x() { b(); crate::c(); }\n";
        let start = old.find("b();").unwrap() as u32;
        assert_eq!(map_range(old, new, start, start + 4), ["b();"]);
    }

    #[test]
    fn repeated_lines() {
        let old = "}\n}\nfn a() {}\n}\n}\n";
        let new = "}\nfn a() {}\n}\n}\n";
        let start = old.find("fn").unwrap() as u32;
        assert_eq!(map_range(old, new, start, start + 9), ["fn a() {}"]);
    }

    #[test]
    fn line_inserted_before_edited_line() {
        let old = "mod a {\n    fn foo() { x::bar(); }\n}\n";
        let new = "mod a {\n    use crate::y;\n\n    fn foo() { y::bar(); }\n}\n";
        let start = old.find("fn").unwrap() as u32;
        let end = old.find(" }\n}").unwrap() as u32 + 2;
        assert_eq!(map_range(old, new, start, end)[0], "fn foo() { y::bar(); }");
    }

    #[test]
    fn moved_text_is_masked() {
        let old = "mod a {\n    fn foo() {\n        x();\n    }\n}\nmod b {\n    fn bar() {}\n}\n";
        let new = "mod a {}\nmod b {\n    fn bar() {}\n\n    fn foo() {\n        x();\n    }\n}\n";
        let moved_old = old.find("fn foo").unwrap() as u32;
        let moved_new = new.find("fn foo").unwrap() as u32;
        let moved_len = TextSize::of("fn foo() {\n        x();\n    }");
        let old_masked = mask_ranges(
            old,
            std::iter::once(TextRange::at(TextSize::new(moved_old), moved_len)),
            '\u{1}',
        );
        let new_masked = mask_ranges(
            new,
            std::iter::once(TextRange::at(TextSize::new(moved_new), moved_len)),
            '\u{2}',
        );
        let start = old.find("fn bar").unwrap() as u32;
        let candidates = OffsetMap::new(&old_masked, &new_masked).candidate_ranges(TextRange::new(
            TextSize::new(start),
            TextSize::new(start + 11),
        ));
        assert_eq!(candidates[0].substring(new), "fn bar() {}");
    }

    #[test]
    fn longest_increasing() {
        let pairs = [(0, 3), (1, 0), (2, 1), (3, 4), (4, 2), (5, 5)];
        assert_eq!(
            longest_increasing_subsequence(&pairs),
            [(1, 0), (2, 1), (4, 2), (5, 5)]
        );
    }
}
