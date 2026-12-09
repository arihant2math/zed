//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/move/common/RsMoveConflictsDetector.kt

use rover_base::stdext::{MultiMap, UtilsStrExt};
use rover_base::user_data::Key;
use rover_core::presentation::rs_description_provider::{
    ElementDescriptionLocation, RsDescriptionProvider,
};
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
    set_tree_context,
};
use rover_core::psi::ext::{
    AnyRsFieldDecl, AnyRsQualifiedNamedElement, AnyRsStructOrEnumItemElement, RsElementExt,
    RsImplItemExt, RsMod, RsModExt, RsReferenceElement, RsStructLiteralFieldExt, RsVisibility,
    RsVisibilityRsVisibleExt, RsVisible, check_orphan_rules,
};
use rover_core::psi::rs_code_fragment_factory::TMP_MOD_NAME;
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ref_::RsReference;
use rover_core::stubs::index::rs_modules_index::RsModulesIndex;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsDotExpr, RsEnumVariant, RsImplItem, RsModItem, RsPatField, RsPatTupleStruct, RsPath,
    RsStructItem, RsStructLiteralField,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::{FxHashMap, FxHashSet};

use super::{
    ElementToMove, RsMoveReferenceInfo, RsMoveUtil, moved_elements_deep_descendants_of_type,
    moved_elements_shallow_descendants_of_type,
};
use crate::utils::SearchByOffsetPsiElementExt;

/// Collects the conflicts of a move: references that become inaccessible and impls that become
/// incoherent.
pub struct RsMoveConflictsDetector<'db> {
    pub db: &'db RoverDb,
    elements_to_move: Vec<ElementToMove>,
    source_mod: AnyRsMod,
    target_mod: AnyRsMod,
    pub items_to_make_public: FxHashSet<AnyRsElement>,
}

impl<'db> RsMoveConflictsDetector<'db> {
    pub const RS_ELEMENT_FOR_CHECK_INSIDE_REFERENCES_VISIBILITY: Key<AnyRsElement> =
        Key::new("RS_ELEMENT_FOR_CHECK_INSIDE_REFERENCES_VISIBILITY");

    pub fn new(
        db: &'db RoverDb,
        elements_to_move: Vec<ElementToMove>,
        source_mod: AnyRsMod,
        target_mod: AnyRsMod,
    ) -> RsMoveConflictsDetector<'db> {
        RsMoveConflictsDetector {
            db,
            elements_to_move,
            source_mod,
            target_mod,
            items_to_make_public: FxHashSet::default(),
        }
    }

    pub fn detect_inside_references_visibility_problems(
        &mut self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        inside_references: &[RsMoveReferenceInfo],
    ) {
        self.update_items_to_make_public(inside_references);
        self.detect_references_visibility_problems(conflicts, inside_references);
        self.detect_private_field_or_method_inside_references(conflicts);
    }

    fn update_items_to_make_public(&mut self, inside_references: &[RsMoveReferenceInfo]) {
        let db = self.db;
        for reference in inside_references {
            let path_old = &reference.path_old_original;
            let Some(usage_mod) = path_old.containing_mod(db) else {
                continue;
            };
            let is_self_reference =
                RsMoveUtil::is_inside_moved_elements(db, path_old, &self.elements_to_move);
            if is_self_reference || usage_mod.super_mods(db).contains(&self.target_mod) {
                continue;
            }
            let item_to_make_public = match &reference.target {
                AnyRsQualifiedNamedElement::File(file) => {
                    file_declaration(db, &RsFile::new(file.clone()))
                        .map(AnyRsElement::from)
                        .or_else(|| to_element(&reference.target))
                }
                target => to_element(target),
            };
            self.items_to_make_public.extend(item_to_make_public);
        }
    }

    pub fn detect_outside_references_visibility_problems(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        outside_references: &[RsMoveReferenceInfo],
    ) {
        self.detect_references_visibility_problems(conflicts, outside_references);
        self.detect_private_field_or_method_outside_references(conflicts);
    }

    fn detect_references_visibility_problems(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        references: &[RsMoveReferenceInfo],
    ) {
        let db = self.db;
        for reference in references {
            let is_accessible = reference
                .path_new_accessible
                .as_ref()
                .is_some_and(|path| RsMoveUtil::is_target_of_each_subpath_accessible(db, path));
            if is_accessible {
                continue;
            }
            if let Some(target) = to_element(&reference.target) {
                add_visibility_conflict(db, conflicts, &reference.path_old_original, &target);
            }
        }
    }

    /// Checks only the references from `source_mod`: finding all references would be very slow
    /// when moving e.g. many files.
    fn detect_private_field_or_method_inside_references(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
    ) {
        let db = self.db;
        let moved_elements_shallow_descendants: FxHashSet<AnyRsElement> =
            moved_elements_shallow_descendants_of_type::<AnyRsElement>(
                db,
                &self.elements_to_move,
                true,
            )
            .into_iter()
            .collect();
        let Some(source_file) = self.source_mod.containing_file(db) else {
            return;
        };
        let elements_to_check = source_file
            .psi()
            .descendants_of_type::<AnyRsElement>(db)
            .into_iter()
            .filter(|element| !moved_elements_shallow_descendants.contains(element));
        self.detect_private_field_or_method_references(
            conflicts,
            elements_to_check,
            &|conflicts, reference, target| {
                self.check_visibility_for_inside_reference(conflicts, reference, target)
            },
        );
    }

    /// Checks the visibility of `target` (an `RsVisible` among the moved items) from
    /// `reference_element` by copying the moved item containing `target` into a temporary child
    /// module of `target_mod`.
    fn check_visibility_for_inside_reference(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        reference_element: &AnyRsElement,
        target: &AnyRsElement,
    ) {
        let db = self.db;
        if matches!(visibility_of(db, target), None | Some(RsVisibility::Public)) {
            return;
        }
        // `containing_mod` of a target expanded by macros is in another file, and the moved items
        // are never expanded by macros.
        let Some(target_containing_mod) = target.ancestor_strict::<AnyRsMod>(db) else {
            return;
        };
        if target_containing_mod != self.source_mod {
            return;
        }
        let Some(item_node) = SyntaxElement::from(target.syntax(db))
            .get_topmost_parent_inside(&target_containing_mod.syntax(db))
            .into_node()
        else {
            return;
        };
        // It is enough to check only references to descendants of moved items (not mods),
        // because if something in inner mod is private, then it was not accessible before move.
        let item_key = item_node_key(&item_node);
        let is_moved_item = self.elements_to_move.iter().any(|element| {
            matches!(element, ElementToMove::ItemToMove(item) if Some(item.node_key()) == item_key)
        });
        if !is_moved_item {
            return;
        }

        let temp_mod_item = RsPsiFactory::new().create_mod_item(TMP_MOD_NAME, "");
        set_tree_context(temp_mod_item.syntax(), self.target_mod.clone().into());
        let temp_mod = AnyRsMod::ModItem(PsiNode::new(temp_mod_item.clone()));
        let mut editor = SyntaxEditor::new(temp_mod_item.syntax().clone());
        RsMoveUtil::add_inner(db, &mut editor, &temp_mod, item_node.clone().into());
        let Ok(edit) = editor.finish() else {
            return;
        };
        set_tree_context(&edit.new_root, self.target_mod.clone().into());

        let Some(target_index) = item_node
            .descendants()
            .position(|node| node == target.syntax(db))
        else {
            return;
        };
        let item_in_temp_mod = edit
            .new_root
            .descendants()
            .find_map(RsModItem::cast)
            .and_then(|temp_mod| {
                temp_mod
                    .syntax()
                    .descendants()
                    .skip(1)
                    .find(|node| node.kind() == item_node.kind())
            });
        let target_in_temp_mod = item_in_temp_mod
            .and_then(|item| item.descendants().nth(target_index))
            .filter(|node| node.kind() == target.raw_kind())
            .and_then(node_element);
        let Some(target_in_temp_mod) = target_in_temp_mod else {
            return;
        };

        let Some(reference_mod) = reference_element.containing_mod(db) else {
            return;
        };
        if is_visible_from(db, &target_in_temp_mod, &reference_mod) == Some(false) {
            add_visibility_conflict(db, conflicts, reference_element, target);
        }
    }

    fn detect_private_field_or_method_outside_references(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
    ) {
        let db = self.db;
        let check_visibility = |conflicts: &mut MultiMap<AnyRsElement, String>,
                                reference: &AnyRsElement,
                                target: &AnyRsElement| {
            let Some(is_visible) = is_visible_from(db, target, &self.target_mod) else {
                return;
            };
            if !RsMoveUtil::is_inside_moved_elements(db, target, &self.elements_to_move)
                && !is_visible
            {
                add_visibility_conflict(db, conflicts, reference, target);
            }
        };
        let elements_to_check =
            moved_elements_deep_descendants_of_type::<AnyRsElement>(db, &self.elements_to_move);
        self.detect_private_field_or_method_references(
            conflicts,
            elements_to_check.into_iter(),
            &check_visibility,
        );
    }

    /// Checks references to fields and methods (field lookups, method calls, struct literal
    /// fields, field patterns, tuple struct patterns and non-simple paths such as UFCS paths) in
    /// `elements_to_check` with `check_visibility(conflicts, reference, target)`.
    fn detect_private_field_or_method_references(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        elements_to_check: impl Iterator<Item = AnyRsElement>,
        check_visibility: &dyn Fn(
            &mut MultiMap<AnyRsElement, String>,
            &AnyRsElement,
            &AnyRsElement,
        ),
    ) {
        let db = self.db;
        fn check_reference<R: RsReferenceElement>(
            db: &RoverDb,
            conflicts: &mut MultiMap<AnyRsElement, String>,
            check_visibility: &dyn Fn(
                &mut MultiMap<AnyRsElement, String>,
                &AnyRsElement,
                &AnyRsElement,
            ),
            reference: &R,
        ) {
            let Some(target) = reference
                .reference(db)
                .and_then(|reference| reference.resolve(db))
            else {
                return;
            };
            if let Some(reference) = to_element(reference) {
                check_visibility(conflicts, &reference, &target);
            }
        }

        for element in elements_to_check {
            if let Some(dot_expr) = element.cast::<PsiNode<RsDotExpr>>() {
                let dot_expr = dot_expr.syntax_node(db);
                if let Some(field_lookup) = dot_expr.field_lookup() {
                    let field_lookup = PsiNode::new(field_lookup);
                    check_reference(db, conflicts, check_visibility, &field_lookup);
                } else if let Some(method_call) = dot_expr.method_call() {
                    let method_call = PsiNode::new(method_call);
                    check_reference(db, conflicts, check_visibility, &method_call);
                }
            } else if let Some(field) = element.cast::<PsiNode<RsStructLiteralField>>() {
                let Some(field_decl) = field.resolve_to_declaration(db) else {
                    continue;
                };
                if let Some(field_decl) = to_element(&field_decl) {
                    check_visibility(conflicts, &element, &field_decl);
                }
            } else if let Some(pat_field) = element.cast::<PsiNode<RsPatField>>() {
                let Some(pat_binding) = pat_field.syntax_node(db).pat_binding() else {
                    continue;
                };
                check_reference(db, conflicts, check_visibility, &PsiNode::new(pat_binding));
            } else if let Some(pat) = element.cast::<PsiNode<RsPatTupleStruct>>() {
                // It is ok to use `resolve` and not `deep_resolve` here
                // because type aliases can't be used in destructuring tuple struct:
                let Some(struct_) = pat
                    .syntax_node(db)
                    .path()
                    .map(PsiNode::new)
                    .and_then(|path| path.reference(db))
                    .and_then(|reference| reference.resolve(db))
                    .and_then(|resolved| resolved.cast::<PsiNode<RsStructItem>>())
                else {
                    continue;
                };
                let Some(tuple_fields) = struct_.tuple_fields(db) else {
                    continue;
                };
                for field in tuple_fields.tuple_field_decl_list(db) {
                    if let Some(field) = to_element(&field) {
                        check_visibility(conflicts, &element, &field);
                    }
                }
            } else if let Some(path) = element.cast::<PsiNode<RsPath>>() {
                // Conflicts for simple paths are handled using `path_new_accessible`/`path_new_fallback` machinery
                let is_inside_simple_path = path
                    .ancestors(db)
                    .map_while(|ancestor| ancestor.cast::<RsPath>())
                    .any(|path| RsMoveUtil::is_simple_path(db, &path));
                if !is_inside_simple_path && !RsMoveUtil::starts_with_self(db, &path) {
                    // Here we handle e.g. UFCS paths: `Struct1::method1`
                    check_reference(db, conflicts, check_visibility, &path);
                }
            }
        }
    }

    /// Checks impls when moving to another crate.
    ///
    /// Inherent impls must be defined in the same crate as the type (E0116): a moved inherent
    /// impl must be moved together with its type, and a moved struct or enum must be moved
    /// together with all its inherent impls. Impls for trait objects are not checked.
    ///
    /// Trait impls must satisfy the orphan rules (E0117): for a moved trait impl
    /// `impl<P1..=Pn> Trait<T1..=Tn> for T0`, either the trait is in the target crate or one of
    /// `T0..=Tn` is local. Uncovering is not checked.
    pub fn check_impls(&self, conflicts: &mut MultiMap<AnyRsElement, String>) {
        let db = self.db;
        if self.source_mod.crate_root(db) == self.target_mod.crate_root(db) {
            return;
        }

        let structs_to_move: FxHashSet<AnyRsStructOrEnumItemElement> =
            moved_elements_deep_descendants_of_type::<AnyRsStructOrEnumItemElement>(
                db,
                &self.elements_to_move,
            )
            .into_iter()
            .collect();
        let impls_to_move = moved_elements_deep_descendants_of_type::<PsiNode<RsImplItem>>(
            db,
            &self.elements_to_move,
        );
        let (inherent_impls_to_move, trait_impls_to_move): (Vec<_>, Vec<_>) = impls_to_move
            .into_iter()
            .partition(|impl_| impl_.trait_ref(db).is_none());
        let inherent_impls_to_move: FxHashSet<_> = inherent_impls_to_move.into_iter().collect();

        self.check_struct_is_moved_together_with_inherent_impl(
            conflicts,
            &structs_to_move,
            &inherent_impls_to_move,
        );
        self.check_inherent_impl_is_moved_together_with_struct(
            conflicts,
            &structs_to_move,
            &inherent_impls_to_move,
        );

        let mut checked = FxHashSet::default();
        for impl_ in trait_impls_to_move {
            if checked.insert(impl_.clone()) {
                self.check_trait_impl_is_coherent_after_move(conflicts, &impl_);
            }
        }
    }

    fn check_trait_impl_is_coherent_after_move(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        impl_: &PsiNode<RsImplItem>,
    ) {
        let db = self.db;
        let target_crate_root = self.target_mod.crate_root(db);
        let is_local_after_move = |element: &AnyRsElement| {
            element.crate_root(db) == target_crate_root
                || RsMoveUtil::is_inside_moved_elements(db, element, &self.elements_to_move)
        };
        if !check_orphan_rules(db, impl_, &is_local_after_move) {
            conflicts.put_value(
                impl_.clone().into(),
                "Orphan rules check failed for trait implementation after move".to_owned(),
            );
        }
    }

    fn check_struct_is_moved_together_with_inherent_impl(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        structs_to_move: &FxHashSet<AnyRsStructOrEnumItemElement>,
        inherent_impls_to_move: &FxHashSet<PsiNode<RsImplItem>>,
    ) {
        let db = self.db;
        for impl_ in inherent_impls_to_move {
            let Some(struct_) = impl_.implementing_type(db).map(|type_| type_.item) else {
                continue;
            };
            if !structs_to_move.contains(&struct_) {
                conflicts.put_value(impl_.clone().into(), moved_together_message(db, &struct_));
            }
        }
    }

    /// Only finds inherent impls in the files of the moved structs, where they usually are.
    fn check_inherent_impl_is_moved_together_with_struct(
        &self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        structs_to_move: &FxHashSet<AnyRsStructOrEnumItemElement>,
        inherent_impls_to_move: &FxHashSet<PsiNode<RsImplItem>>,
    ) {
        let db = self.db;
        let mut structs_by_file: Vec<(_, Vec<&AnyRsStructOrEnumItemElement>)> = Vec::new();
        for struct_ in structs_to_move {
            let Some(file) = struct_.containing_file(db) else {
                continue;
            };
            match structs_by_file.iter_mut().find(|(it, _)| *it == file) {
                Some((_, structs)) => structs.push(struct_),
                None => structs_by_file.push((file, vec![struct_])),
            }
        }

        for (file, structs_to_move_in_file) in structs_by_file {
            // not working if there is inherent impl in other file
            // but usually struct and its inherent impls belong to same file
            let mut struct_inherent_impls: FxHashMap<
                AnyRsStructOrEnumItemElement,
                Vec<PsiNode<RsImplItem>>,
            > = FxHashMap::default();
            for impl_ in file.psi().descendants_of_type::<PsiNode<RsImplItem>>(db) {
                if impl_.trait_ref(db).is_some() {
                    continue;
                }
                if let Some(type_) = impl_.implementing_type(db) {
                    struct_inherent_impls
                        .entry(type_.item)
                        .or_default()
                        .push(impl_);
                }
            }
            for struct_ in structs_to_move_in_file {
                let Some(impls) = struct_inherent_impls.get(struct_) else {
                    continue;
                };
                for impl_ in impls
                    .iter()
                    .filter(|impl_| !inherent_impls_to_move.contains(impl_))
                {
                    conflicts.put_value(impl_.clone().into(), moved_together_message(db, struct_));
                }
            }
        }
    }
}

/// Reports that `reference` uses `target`, which will be inaccessible after the move.
pub fn add_visibility_conflict(
    db: &RoverDb,
    conflicts: &mut MultiMap<AnyRsElement, String>,
    reference: &AnyRsElement,
    target: &AnyRsElement,
) {
    let reference_description = match reference.containing_mod(db) {
        Some(containing_mod) => description(db, &containing_mod.into()),
        None => description(db, reference),
    };
    let target_description = description(db, target);
    let message = format!(
        "{reference_description} uses {target_description} which will be inaccessible after move"
    );
    conflicts.put_value(reference.clone(), message.capitalized());
}

fn description(db: &RoverDb, element: &AnyRsElement) -> String {
    RsDescriptionProvider
        .get_element_description(
            db,
            element,
            ElementDescriptionLocation::Refactoring {
                include_parent: true,
            },
        )
        .unwrap_or_else(|| format!("{:?}", element.kind()))
}

fn moved_together_message(db: &RoverDb, struct_: &AnyRsStructOrEnumItemElement) -> String {
    let struct_description =
        to_element(struct_).map_or_else(String::new, |it| description(db, &it));
    format!("Inherent implementation should be moved together with {struct_description}")
}

fn to_element(element: &impl PsiElement) -> Option<AnyRsElement> {
    AnyRsElement::from_psi_node(element.psi())
}

fn node_element(node: SyntaxNode) -> Option<AnyRsElement> {
    AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(node)))
}

fn item_node_key(node: &SyntaxNode) -> Option<rover_syntax::ptr::NodeKey> {
    let item = AnyRsItemElement::from_psi_node(PsiNode::new(RsNode::from(node.clone())))?;
    Some(item.node_key())
}

/// The visibility of `element`, or `None` if it is not an `RsVisible`.
fn visibility_of(db: &RoverDb, element: &AnyRsElement) -> Option<RsVisibility> {
    if let Some(it) = element.cast::<AnyRsMod>() {
        return Some(it.visibility(db));
    }
    if let Some(it) = element.cast::<AnyRsItemElement>() {
        return Some(it.visibility(db));
    }
    if let Some(it) = element.cast::<AnyRsFieldDecl>() {
        return Some(it.visibility(db));
    }
    element
        .cast::<PsiNode<RsEnumVariant>>()
        .map(|it| it.visibility(db))
}

/// Whether `element` is visible from `mod_`, or `None` if it is not an `RsVisible`.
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
    element
        .cast::<PsiNode<RsEnumVariant>>()
        .map(|it| it.is_visible_from(db, mod_))
}

/// The first `mod` declaration of the file module.
fn file_declaration(
    db: &RoverDb,
    file: &RsFile,
) -> Option<PsiNode<rover_syntax::generated::nodes::RsModDeclItem>> {
    let original = file.original_file(db).as_file()?.clone();
    if original.psi_node().is_crate_root(db) {
        return None;
    }
    RsModulesIndex::get_declarations_for(db, &original)
        .into_iter()
        .next()
}
