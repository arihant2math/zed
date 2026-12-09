use std::rc::Rc;

use indexmap::IndexMap;
use rover_base::ids::FileId;
use rover_base::stdext::MultiMap;
use rover_core::import::RsImportHelper;
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode,
};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsMethodOrPath, AnyRsQualifiedNamedElement, RsAbstractableExt,
    RsAbstractableOwner, RsQualifiedNamedElement, RsReferenceElement, RsReferenceElementBase,
    RsTraitRefExt, filter_in_scope,
};
use rover_core::psi::rs_code_fragment_factory::RsCodeFragmentFactory;
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::Namespaces;
use rover_db::RoverDb;
use rover_db::edit::{PsiTransaction, PsiTransactionError};
use rover_syntax::generated::nodes::{RsModItem, RsTraitItem};
use rover_syntax::parser::rust_parser_util::PathParsingMode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};
use smol_str::SmolStr;

use super::{
    ElementToMove, RsMovePathHelper, RsMoveUtil, add_import, add_visibility_conflict,
    moved_elements_shallow_descendants_of_type,
};

/// Adds the trait imports needed to resolve references to trait associated items
/// (`expr.trait_method()`, `Trait::trait_method(expr)`, `Trait::AssocConst`):
/// - outside references, from moved items to methods of traits in scope of `source_mod`;
/// - inside references, from items of `source_mod` to methods of moved traits.
pub struct RsMoveTraitMethodsProcessor<'db> {
    pub db: &'db RoverDb,
    psi_factory: RsPsiFactory,
    source_mod: AnyRsMod,
    source_mod_path: Option<String>,
    target_mod: AnyRsMod,
    path_helper: Rc<RsMovePathHelper<'db>>,
    /// The trait and its use path for each reference that needs a trait import. The keys
    /// identify references independently of the syntax trees, which are replaced by the move.
    trait_use_paths: FxHashMap<ReferenceKey, (PsiNode<RsTraitItem>, String)>,
}

/// Identifies a reference to a trait associated item among the references inside the same
/// scope: the moved element it is inside (`None` for references inside the source module), its
/// kind, its name and the number of references of that kind and name before it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ReferenceKey {
    moved_element: Option<usize>,
    is_method_call: bool,
    name: Option<SmolStr>,
    occurrence: usize,
}

type KeyedReference = (ReferenceKey, AnyRsMethodOrPath);

impl<'db> RsMoveTraitMethodsProcessor<'db> {
    pub fn new(
        db: &'db RoverDb,
        psi_factory: RsPsiFactory,
        source_mod: AnyRsMod,
        target_mod: AnyRsMod,
        path_helper: Rc<RsMovePathHelper<'db>>,
    ) -> RsMoveTraitMethodsProcessor<'db> {
        let source_mod_path = source_mod.crate_relative_path(db);
        RsMoveTraitMethodsProcessor {
            db,
            psi_factory,
            source_mod,
            source_mod_path,
            target_mod,
            path_helper,
            trait_use_paths: FxHashMap::default(),
        }
    }

    pub fn preprocess_outside_references(
        &mut self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        elements_to_move: &[ElementToMove],
    ) {
        let db = self.db;
        let target_mod = self.target_mod.clone();
        let references = get_references_to_trait_assoc_items(db, elements_to_move);
        self.preprocess_references_to_trait_assoc_items(
            references,
            conflicts,
            &|trait_| {
                RsImportHelper::find_path(
                    db,
                    &target_mod,
                    &AnyRsQualifiedNamedElement::TraitItem(trait_.clone()),
                )
            },
            &|trait_| !RsMoveUtil::is_inside_moved_elements(db, trait_, elements_to_move),
        );
    }

    pub fn preprocess_inside_references(
        &mut self,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        elements_to_move: &[ElementToMove],
    ) {
        let db = self.db;
        let traits_to_move: FxHashSet<PsiNode<RsTraitItem>> = elements_to_move
            .iter()
            .filter_map(|element| match element {
                ElementToMove::ItemToMove(AnyRsItemElement::TraitItem(trait_)) => {
                    Some(trait_.clone())
                }
                _ => None,
            })
            .collect();
        if traits_to_move.is_empty() {
            return;
        }
        let references = get_references_inside_mod(db, &self.source_mod, |reference| {
            !RsMoveUtil::is_inside_moved_elements(db, reference, elements_to_move)
        });
        let source_mod = AnyRsElement::from(self.source_mod.clone());
        let path_helper = Rc::clone(&self.path_helper);
        self.preprocess_references_to_trait_assoc_items(
            references,
            conflicts,
            &|trait_| {
                let trait_ = AnyRsQualifiedNamedElement::TraitItem(trait_.clone());
                Some(
                    path_helper
                        .find_path_after_move(&source_mod, &trait_)?
                        .text(db),
                )
            },
            &|trait_| traits_to_move.contains(trait_),
        );
    }

    fn preprocess_references_to_trait_assoc_items(
        &mut self,
        references: Vec<KeyedReference>,
        conflicts: &mut MultiMap<AnyRsElement, String>,
        find_trait_use_path: &dyn Fn(&PsiNode<RsTraitItem>) -> Option<String>,
        should_process_trait: &dyn Fn(&PsiNode<RsTraitItem>) -> bool,
    ) {
        let db = self.db;
        for (key, reference) in references {
            let Some(assoc_item) =
                resolve(db, &reference).and_then(|element| element.cast::<AnyRsAbstractable>())
            else {
                continue;
            };
            if matches!(assoc_item, AnyRsAbstractable::TypeAlias(_)) {
                continue;
            }
            let Some(trait_) = get_trait(db, &assoc_item) else {
                continue;
            };
            if !should_process_trait(&trait_) {
                continue;
            }

            match find_trait_use_path(&trait_) {
                None => {
                    let Some(reference_element) = AnyRsElement::from_psi_node(reference.psi())
                    else {
                        continue;
                    };
                    let target = assoc_item
                        .super_item(db)
                        .and_then(|item| AnyRsElement::from_psi_node(item.psi()))
                        .or_else(|| AnyRsElement::from_psi_node(trait_.psi()));
                    if let Some(target) = target {
                        add_visibility_conflict(db, conflicts, &reference_element, &target);
                    }
                }
                Some(trait_use_path) => {
                    self.trait_use_paths.insert(key, (trait_, trait_use_path));
                }
            }
        }
    }

    pub fn add_trait_imports_for_outside_references(
        &self,
        elements_to_move: &[ElementToMove],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        let references = get_references_to_trait_assoc_items(self.db, elements_to_move);
        self.add_trait_imports_for_references(&references, transaction)
    }

    pub fn add_trait_imports_for_inside_references(
        &self,
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        let source_mod = self.current_source_mod();
        let references = get_references_inside_mod(self.db, &source_mod, |_| true);
        self.add_trait_imports_for_references(&references, transaction)
    }

    fn add_trait_imports_for_references(
        &self,
        references: &[KeyedReference],
        transaction: &mut PsiTransaction,
    ) -> Result<(), PsiTransactionError> {
        let db = self.db;
        let mut editors: IndexMap<FileId, SyntaxEditor, FxBuildHasher> = IndexMap::default();
        for (key, reference) in references {
            let Some((trait_, trait_use_path)) = self.trait_use_paths.get(key) else {
                continue;
            };
            let Some(reference_element) = AnyRsElement::from_psi_node(reference.psi()) else {
                continue;
            };
            let trait_ = self.find_trait_now(&reference_element, trait_, trait_use_path);
            // can't check `reference.reference.resolve() != null`, because it is always not null
            if !filter_in_scope(db, [trait_], reference).is_empty() {
                continue;
            }
            let syntax = reference.syntax(db);
            let Some(file_id) = syntax.file_id() else {
                continue;
            };
            let editor = editors
                .entry(file_id)
                .or_insert_with(|| SyntaxEditor::new(syntax));
            add_import(
                db,
                editor,
                &self.psi_factory,
                &reference_element,
                trait_use_path,
                None,
            );
        }
        for editor in editors.into_values() {
            transaction.add_syntax_edit(editor)?;
        }
        Ok(())
    }

    /// The trait found by `trait_use_path` from `reference`, since `trait_` belongs to the
    /// syntax trees from before the move. `trait_` is used if the path doesn't resolve.
    fn find_trait_now(
        &self,
        reference: &AnyRsElement,
        trait_: &PsiNode<RsTraitItem>,
        trait_use_path: &str,
    ) -> PsiNode<RsTraitItem> {
        let db = self.db;
        RsCodeFragmentFactory::new(db)
            .create_path(
                trait_use_path,
                reference,
                PathParsingMode::Type,
                Namespaces::TYPES_N_VALUES,
            )
            .and_then(|path| path.reference(db)?.resolve(db))
            .and_then(|target| target.cast::<PsiNode<RsTraitItem>>())
            .unwrap_or_else(|| trait_.clone())
    }

    /// The source module in the current version of its file.
    fn current_source_mod(&self) -> AnyRsMod {
        let db = self.db;
        let current = (|| {
            let file = RsFile::from_file_id(db, self.source_mod.psi().file_id()?)?;
            match &self.source_mod {
                AnyRsMod::File(_) => Some(AnyRsMod::from(file)),
                AnyRsMod::ModItem(_) => {
                    let path = self.source_mod_path.as_ref()?;
                    file.psi_node()
                        .descendants_of_type::<PsiNode<RsModItem>>(db)
                        .into_iter()
                        .map(AnyRsMod::ModItem)
                        .find(|mod_| mod_.crate_relative_path(db).as_ref() == Some(path))
                }
            }
        })();
        current.unwrap_or_else(|| self.source_mod.clone())
    }
}

fn resolve(db: &RoverDb, reference: &AnyRsMethodOrPath) -> Option<AnyRsElement> {
    match reference {
        AnyRsMethodOrPath::Path(path) => path.reference(db)?.resolve(db),
        AnyRsMethodOrPath::MethodCall(method_call) => method_call.reference(db)?.resolve(db),
    }
}

fn get_references_to_trait_assoc_items(
    db: &RoverDb,
    elements_to_move: &[ElementToMove],
) -> Vec<KeyedReference> {
    let references = elements_to_move.iter().enumerate().map(|(index, element)| {
        let references = moved_elements_shallow_descendants_of_type::<AnyRsMethodOrPath>(
            db,
            std::slice::from_ref(element),
            false,
        );
        (Some(index), references)
    });
    keyed_references(db, references)
}

fn get_references_inside_mod(
    db: &RoverDb,
    mod_: &AnyRsMod,
    filter: impl Fn(&AnyRsMethodOrPath) -> bool,
) -> Vec<KeyedReference> {
    let references = mod_
        .descendants_of_type::<AnyRsMethodOrPath>(db)
        .into_iter()
        .filter(filter)
        .collect();
    keyed_references(db, [(None, references)])
}

fn keyed_references(
    db: &RoverDb,
    groups: impl IntoIterator<Item = (Option<usize>, Vec<AnyRsMethodOrPath>)>,
) -> Vec<KeyedReference> {
    let mut occurrences: FxHashMap<(Option<usize>, bool, Option<SmolStr>), usize> =
        FxHashMap::default();
    let mut result = Vec::new();
    for (moved_element, references) in groups {
        for reference in references {
            let (is_method_call, name) = match &reference {
                AnyRsMethodOrPath::Path(path) => (false, path.reference_name(db)),
                AnyRsMethodOrPath::MethodCall(call) => (true, call.reference_name(db)),
            };
            let count = occurrences
                .entry((moved_element, is_method_call, name.clone()))
                .or_default();
            let key = ReferenceKey {
                moved_element,
                is_method_call,
                name,
                occurrence: *count,
            };
            *count += 1;
            result.push((key, reference));
        }
    }
    result
}

/// The trait declaring `item`, or the trait implemented by the impl containing it.
fn get_trait(db: &RoverDb, item: &AnyRsAbstractable) -> Option<PsiNode<RsTraitItem>> {
    match item.owner(db) {
        RsAbstractableOwner::Trait(trait_) => Some(trait_),
        RsAbstractableOwner::Impl { impl_, .. } => impl_.trait_ref(db)?.resolve_to_trait(db),
        RsAbstractableOwner::Free | RsAbstractableOwner::Foreign => None,
    }
}
