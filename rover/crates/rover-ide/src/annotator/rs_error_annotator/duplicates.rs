//! Errors of items defined more than once in the same scope and namespace.

use std::collections::BTreeMap;
use std::sync::Arc;

use indexmap::IndexMap;
use parking_lot::Mutex;
use rover_base::bundle::RsBundle;
use rover_base::user_data::Key;
use rover_core::lang_core::compiler_feature::CompilerFeature;
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::*;
use rover_core::resolve::Namespace;
use rover_core::resolve::namespace::{
    NamespaceRsNamedElementExt, NamespaceRsUseSpeckExt, TYPES, TYPES_N_VALUES,
};
use rover_core::resolve::scope_entry::Namespaces;
use rover_core::types::ty::{Ty, TyInteger};
use rover_core::utils::evaluation::const_expr_evaluator::ConstExprEvaluatorRsExprExt;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, RsErrorCode};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsEnumBody, RsEnumItem, RsEnumVariant, RsFunction, RsModItem, RsNamedFieldDecl, RsStructItem,
    RsTraitItem, RsTypeParameter,
};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::framework::annotator::token_key;

use super::{Checker, has_kind, is_kind, psi_of};

impl Checker<'_, '_> {
    pub(super) fn check_struct_item(&mut self, item: &PsiNode<RsStructItem>) {
        self.check_duplicates_in_context(item);
    }

    pub(super) fn check_mod_item(&mut self, item: &PsiNode<RsModItem>) {
        self.check_duplicates_in_context(item);
    }

    pub(super) fn check_named_field_decl(&mut self, field: &PsiNode<RsNamedFieldDecl>) {
        self.check_duplicates_in_context(field);
    }

    pub(super) fn check_trait_item(&mut self, item: &PsiNode<RsTraitItem>) {
        self.check_duplicates_in_context(item);
    }

    pub(super) fn check_type_parameter(&mut self, parameter: &PsiNode<RsTypeParameter>) {
        self.check_duplicates_in_context(parameter);
    }

    pub(super) fn check_enum_item(&mut self, item: &PsiNode<RsEnumItem>) {
        let db = self.db;
        self.check_duplicates_in_context(item);
        if let Some(body) = item.enum_body(db) {
            self.check_duplicate_enum_variants(&body);
        }
        if !has_repr_int_type(db, item)
            && has_struct_or_tuple_enum_variant_with_discriminant(db, item)
        {
            let node = item.syntax_node(db);
            let element = node
                .identifier()
                .or_else(|| node.enum_())
                .map_or_else(|| item.node_key(), |it| token_key(&it));
            self.add(RsDiagnostic::new(
                element,
                RsDiagnosticKind::ReprIntRequired,
            ));
        }
    }

    pub(super) fn check_enum_variant(&mut self, variant: &PsiNode<RsEnumVariant>) {
        let db = self.db;
        self.check_duplicates_in_context(variant);
        let Some(discr) = variant.syntax_node(db).variant_discriminant() else {
            return;
        };
        if variant.block_fields(db).is_some() || variant.tuple_fields(db).is_some() {
            let element = match discr.expr() {
                Some(expr) => SyntaxElement::Node(expr.syntax().clone()),
                None => SyntaxElement::Node(discr.syntax().clone()),
            };
            self.check_feature(
                CompilerFeature::arbitrary_enum_discriminant(),
                element,
                &RsBundle::message("discriminant.on.a.non.unit.variant", &[]),
            );
        }
    }

    fn check_duplicate_enum_variants(&mut self, body: &PsiNode<RsEnumBody>) {
        let db = self.db;
        struct VariantInfo {
            variant: PsiNode<RsEnumVariant>,
            already_reported: bool,
        }

        let Some(enum_) = body.parent(db).and_then(|it| it.cast::<RsEnumItem>()) else {
            return;
        };
        let repr_type = Ty::integer(enum_.repr_type(db));
        let mut discr_counter: i64 = 0;
        let mut index_to_variant: FxHashMap<i64, VariantInfo> = FxHashMap::default();
        for variant in body.enum_variant_list(db) {
            let expr = variant
                .syntax_node(db)
                .variant_discriminant()
                .and_then(|it| it.expr())
                .map(PsiNode::new);
            let int = match expr {
                Some(expr) => match expr.evaluate(db, &repr_type, None).as_long() {
                    Some(value) => Some(value),
                    None => return,
                },
                None => None,
            };
            let idx = int.unwrap_or(discr_counter);
            discr_counter = idx.wrapping_add(1);

            match index_to_variant.get_mut(&idx) {
                Some(previous) => {
                    self.add(RsDiagnostic::duplicate_enum_discriminant(db, variant, idx));
                    if !previous.already_reported {
                        previous.already_reported = true;
                        let previous_variant = previous.variant.clone();
                        self.add(RsDiagnostic::duplicate_enum_discriminant(
                            db,
                            previous_variant,
                            idx,
                        ));
                    }
                }
                None => {
                    index_to_variant.insert(
                        idx,
                        VariantInfo {
                            variant,
                            already_reported: false,
                        },
                    );
                }
            }
        }
    }

    pub(super) fn check_duplicates_in_context<T: RsNameIdentifierOwner>(&mut self, element: &T) {
        let scope = element.context(self.db);
        self.check_duplicates(element, scope, false);
    }

    pub(super) fn check_duplicates<T: RsNameIdentifierOwner>(
        &mut self,
        element: &T,
        scope: Option<PsiNode<RsNode>>,
        recursively: bool,
    ) {
        let db = self.db;
        let Some(scope) = scope else {
            return;
        };
        if element.is_cfg_unknown(db) {
            return;
        }
        let owner = if has_kind(&scope, SyntaxKind::MEMBERS) {
            match scope.parent(db) {
                Some(parent) => parent,
                None => return,
            }
        } else {
            scope.clone()
        };
        let duplicates_map = self.duplicates_by_namespace(&scope, recursively);
        let Some(element_key) = AnyRsElement::from_psi_node(element.psi()) else {
            return;
        };
        let Some(info) = duplicates_map.get(&element_key) else {
            return;
        };
        let name = info.name.clone();

        let identifier = element
            .name_identifier(db)
            .map_or_else(|| element.node_key(), |it| token_key(&it));
        let diagnostic = match element.kind() {
            SyntaxKind::NAMED_FIELD_DECL => RsDiagnostic::new(
                identifier,
                RsDiagnosticKind::DuplicateFieldError { field_name: name },
            ),
            SyntaxKind::ENUM_VARIANT => RsDiagnostic::duplicate_definition_error(
                identifier,
                Namespace::Types,
                name,
                &owner,
                RsErrorCode::E0428,
            ),
            SyntaxKind::LIFETIME_PARAMETER
            | SyntaxKind::TYPE_PARAMETER
            | SyntaxKind::CONST_PARAMETER => RsDiagnostic::new(
                identifier,
                RsDiagnosticKind::DuplicateGenericParameterError {
                    generic_param_name: name,
                },
            ),
            SyntaxKind::PAT_BINDING if has_kind(&owner, SyntaxKind::VALUE_PARAMETER_LIST) => {
                let parent = owner.parent(db).and_then(|it| it.cast::<RsFunction>());
                // Reported by RsDuplicatedTraitMethodBindingInspection
                if let Some(parent) = parent
                    && matches!(parent.owner(db), RsAbstractableOwner::Trait(_))
                    && parent.is_abstract(db)
                {
                    return;
                }
                RsDiagnostic::new(
                    identifier,
                    RsDiagnosticKind::DuplicateBindingError { field_name: name },
                )
            }
            _ if has_kind(&owner, SyntaxKind::IMPL_ITEM) => RsDiagnostic::new(
                identifier,
                RsDiagnosticKind::DuplicateAssociatedItemError { field_name: name },
            ),
            _ => {
                let mut other_duplicates = info
                    .elements
                    .iter()
                    .filter(|it| **it != element_key)
                    .map(|it| it.kind());
                let error_code = if other_duplicates.clone().all(|kind| {
                    kind != SyntaxKind::USE_SPECK && kind != SyntaxKind::EXTERN_CRATE_ITEM
                }) {
                    RsErrorCode::E0428
                } else if other_duplicates.any(|kind| kind == SyntaxKind::USE_SPECK) {
                    RsErrorCode::E0255
                } else {
                    RsErrorCode::E0260
                };
                RsDiagnostic::duplicate_definition_error(
                    identifier,
                    info.namespace,
                    name,
                    &owner,
                    error_code,
                )
            }
        };
        self.add(diagnostic);
    }

    /// The elements of `owner` defined more than once in a namespace, cached in the annotation
    /// session.
    pub(super) fn duplicates_by_namespace(
        &self,
        owner: &PsiNode<RsNode>,
        recursively: bool,
    ) -> Arc<DuplicatesMap> {
        let db = self.db;
        if is_kind(owner.parent(db).as_ref(), SyntaxKind::FN_POINTER_TYPE) {
            return Arc::default();
        }

        let file_map = self
            .holder
            .current_annotation_session()
            .user_data
            .get_or_insert_with(&DUPLICATES_BY_SCOPE, || Mutex::new(FxHashMap::default()));
        let owner_key = owner.node_key();
        if let Some(duplicates) = file_map.lock().get(&owner_key) {
            return duplicates.clone();
        }

        let mut items_all: BTreeMap<Namespace, IndexMap<SmolStr, Vec<AnyRsElement>>> =
            BTreeMap::new();
        let mut add_item = |item: AnyRsElement, namespaces: Namespaces, name: SmolStr| {
            if !item.exists_after_expansion(db) || item.is_cfg_unknown(db) {
                return;
            }
            for namespace in namespaces.namespaces() {
                items_all
                    .entry(namespace)
                    .or_default()
                    .entry(name.clone())
                    .or_default()
                    .push(item.clone());
            }
        };

        if let Some(items_owner) = AnyRsItemsOwner::from_psi_node(owner.clone()) {
            let expanded_items = items_owner.expanded_items_cached(db);
            for import in &expanded_items.imports {
                let Some(use_speck) = import.use_speck(db) else {
                    continue;
                };
                let mut leaf_specks = Vec::new();
                use_speck.for_each_leaf_speck(db, &mut |speck| leaf_specks.push(speck));
                for speck in leaf_specks {
                    if speck.is_star_import(db) {
                        continue;
                    }
                    let Some(name_in_scope) = speck.name_in_scope(db).filter(|it| it != "_") else {
                        continue;
                    };
                    let namespaces = NamespaceRsUseSpeckExt::namespaces(&speck, db);
                    add_item(AnyRsElement::from(speck), namespaces, name_in_scope);
                }
            }
            for (name, items) in &expanded_items.named {
                for item in items {
                    if let Some(named) = item.cast::<AnyRsNamedElement>() {
                        let namespaces = namespaces_for_duplicates_check(db, &named);
                        add_item(AnyRsElement::from(named), namespaces, name.clone());
                    }
                }
            }
        } else {
            let mut children = Vec::new();
            named_children(&owner.syntax(db), recursively, &mut children);
            for item in children {
                let Some(name) = item.name(db) else {
                    continue;
                };
                let namespaces = namespaces_for_duplicates_check(db, &item);
                add_item(AnyRsElement::from(item), namespaces, name);
            }
        }

        let mut duplicates = DuplicatesMap::default();
        for (namespace, items_by_name) in items_all {
            for (name, items) in items_by_name {
                if items.len() == 1 {
                    continue;
                }
                for item in &items {
                    duplicates.insert(
                        item.clone(),
                        DuplicateInfo {
                            namespace,
                            name: name.clone(),
                            elements: items.clone(),
                        },
                    );
                }
            }
        }

        let duplicates = Arc::new(duplicates);
        file_map.lock().insert(owner_key, duplicates.clone());
        duplicates
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DuplicateInfo {
    pub(super) namespace: Namespace,
    pub(super) name: SmolStr,
    /// All elements in scope with this `name` and `namespace`.
    pub(super) elements: Vec<AnyRsElement>,
}

type DuplicatesMap = FxHashMap<AnyRsElement, DuplicateInfo>;

/// The duplicates of the scopes of the file, by scope.
static DUPLICATES_BY_SCOPE: Key<Mutex<FxHashMap<NodeKey, Arc<DuplicatesMap>>>> =
    Key::new("org.rust.ide.annotator.RsErrorAnnotator.duplicates");

/// The namespaces checked for duplicates of `element`: const and type parameters with the
/// same name are not allowed even though they live in different namespaces.
fn namespaces_for_duplicates_check(db: &RoverDb, element: &AnyRsNamedElement) -> Namespaces {
    match element {
        AnyRsNamedElement::ConstParameter(_) => TYPES_N_VALUES,
        AnyRsNamedElement::ExternCrateItem(_) => TYPES,
        _ => element.namespaces(db),
    }
}

/// The named elements among the children (or all descendants) of `node`, not entering
/// function pointer types.
fn named_children(node: &SyntaxNode, recursively: bool, result: &mut Vec<AnyRsNamedElement>) {
    if node.kind() == SyntaxKind::FN_POINTER_TYPE.raw() {
        return;
    }
    for child in node.children() {
        if let Some(named) = psi_of::<AnyRsNamedElement>(&child) {
            result.push(named);
        }
        if recursively {
            named_children(&child, true, result);
        }
    }
}

fn has_repr_int_type(db: &RoverDb, owner: &PsiNode<RsEnumItem>) -> bool {
    owner
        .query_attributes(db)
        .repr_attributes(db)
        .into_iter()
        .filter_map(|it| it.meta_item_args(db))
        .flat_map(|it| it.meta_item_list(db))
        .filter_map(|it| it.name(db))
        .any(|name| TyInteger::NAMES.contains(&name.as_str()))
}

fn has_struct_or_tuple_enum_variant_with_discriminant(
    db: &RoverDb,
    enum_: &PsiNode<RsEnumItem>,
) -> bool {
    enum_.enum_body(db).is_some_and(|body| {
        body.enum_variant_list(db).iter().any(|variant| {
            (variant.block_fields(db).is_some() || variant.tuple_fields(db).is_some())
                && variant.syntax_node(db).variant_discriminant().is_some()
        })
    })
}
