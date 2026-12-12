//! Errors of `use` and `extern crate` items: duplicate imports, private re-exports and misplaced `self`.

use rover_base::bundle::RsBundle;
use rover_core::lang_core::compiler_feature::CompilerFeature;
use rover_core::psi::element::{AnyRsElement, AnyRsItemElement, PsiElement, PsiNode, RsElement};
use rover_core::psi::ext::*;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, RsErrorCode};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsExternCrateItem, RsPath, RsUseGroup, RsUseItem, RsUseSpeck,
};

use crate::framework::annotator::token_key;

use super::{Checker, is_kind, node_element};

impl Checker<'_, '_> {
    pub(super) fn check_use_speck(&mut self, use_speck: &PsiNode<RsUseSpeck>) {
        let db = self.db;
        if use_speck.is_star_import(db) || use_speck.use_group(db).is_some() {
            return;
        }
        self.check_duplicate_import(use_speck);
        self.check_reexports(use_speck);
    }

    fn check_duplicate_import(&mut self, use_speck: &PsiNode<RsUseSpeck>) {
        let db = self.db;
        if self.check_duplicate_self_in_use_group(use_speck) {
            return;
        }
        let Some(scope) = use_speck
            .context_strict::<PsiNode<RsUseItem>>(db)
            .and_then(|it| it.context(db))
        else {
            return;
        };
        let duplicates_map = self.duplicates_by_namespace(&scope, false);
        let Some(info) = duplicates_map.get(&AnyRsElement::from(use_speck.clone())) else {
            return;
        };
        let Some(identifier) = use_speck.syntax(db).last_token() else {
            return;
        };
        let speck_key = use_speck.node_key();
        let other_duplicates = info.elements.iter().filter(|it| it.node_key() != speck_key);
        let error_code = if other_duplicates
            .clone()
            .any(|it| it.kind() == SyntaxKind::USE_SPECK)
        {
            RsErrorCode::E0252
        } else if other_duplicates
            .clone()
            .any(|it| it.kind() == SyntaxKind::EXTERN_CRATE_ITEM)
        {
            RsErrorCode::E0254
        } else {
            RsErrorCode::E0255
        };
        self.add(RsDiagnostic::duplicate_definition_error(
            token_key(&identifier),
            info.namespace,
            info.name.clone(),
            &scope,
            error_code,
        ));
    }

    fn check_duplicate_self_in_use_group(&mut self, use_speck: &PsiNode<RsUseSpeck>) -> bool {
        let db = self.db;
        if !is_use_speck_self_import(db, use_speck) {
            return false;
        }
        let Some(use_group) = use_speck.parent(db).and_then(|it| it.cast::<RsUseGroup>()) else {
            return false;
        };
        let self_imports: Vec<_> = use_group
            .use_speck_list(db)
            .into_iter()
            .filter(|it| is_use_speck_self_import(db, it))
            .collect();
        if self_imports.len() >= 2 && self_imports.contains(use_speck) {
            self.add(RsDiagnostic::new(
                use_speck.node_key(),
                RsDiagnosticKind::DuplicateSelfInUseGroup,
            ));
            true
        } else {
            false
        }
    }

    fn check_reexports(&mut self, use_speck: &PsiNode<RsUseSpeck>) {
        let db = self.db;
        let Some(item) = use_speck.ancestor_strict::<PsiNode<RsUseItem>>(db) else {
            return;
        };
        if !item.is_reexport(db) {
            return;
        }
        let Some(path) = use_speck.path(db) else {
            return;
        };
        let targets: Vec<AnyRsItemElement> = path
            .reference(db)
            .map(|it| it.multi_resolve(db))
            .unwrap_or_default()
            .iter()
            .filter_map(|it| it.cast::<AnyRsItemElement>())
            .collect();

        // Targets not accessible from the use element are reported by E0603
        let containing_mod = use_speck.containing_mod(db);
        let item_visibility = item.visibility(db);
        let invalid_targets: Vec<&AnyRsItemElement> = targets
            .iter()
            .filter(|it| {
                containing_mod
                    .as_ref()
                    .is_some_and(|mod_| it.is_visible_from(db, mod_))
            })
            .filter(|it| !can_be_reexported(db, &item_visibility, it))
            .collect();

        // The re-export is allowed if at least one item can be re-exported or nothing is invalid
        if invalid_targets.len() < targets.len() || invalid_targets.is_empty() {
            return;
        }

        let invalid_target = invalid_targets[0].clone();
        let reference_name = path.reference_name(db);
        let context = use_speck.context(db);
        let name = if reference_name.as_deref() == Some("self")
            && is_kind(context.as_ref(), SyntaxKind::USE_GROUP)
        {
            context
                .and_then(|it| it.context(db))
                .and_then(|it| it.cast::<RsUseSpeck>())
                .and_then(|it| it.path(db))
                .and_then(|it| it.reference_name(db))
                .or(reference_name)
        } else {
            reference_name
        };
        let Some(name) = name else {
            return;
        };
        let Some(element) = path.reference_name_element(db) else {
            return;
        };
        self.add(RsDiagnostic::new(
            token_key(&element),
            RsDiagnosticKind::InvalidReexport {
                name,
                exported_item: invalid_target,
            },
        ));
    }

    pub(super) fn check_self_import(&mut self, path: &PsiNode<RsPath>) -> bool {
        let db = self.db;
        if !is_self_import(db, path) {
            return true;
        }
        let Some(element) = path.reference_name_element(db) else {
            return true;
        };
        let Some(parent2) = path.parent(db).and_then(|it| it.parent(db)) else {
            return true;
        };
        match parent2.kind() {
            SyntaxKind::USE_ITEM => {
                self.add(RsDiagnostic::new(
                    token_key(&element),
                    RsDiagnosticKind::SelfImportNotInUseGroup,
                ));
                false
            }
            SyntaxKind::USE_GROUP => {
                let parent3 = parent2.parent(db);
                let parent4 = parent3.as_ref().and_then(|it| it.parent(db));
                let parent3_speck = parent3.as_ref().and_then(|it| it.cast::<RsUseSpeck>());
                if is_kind(parent4.as_ref(), SyntaxKind::USE_ITEM)
                    && parent3_speck.is_some_and(|it| it.path(db).is_none())
                    && path.path(db).is_none()
                {
                    self.add(RsDiagnostic::new(
                        token_key(&element),
                        RsDiagnosticKind::SelfImportInUseGroupWithEmptyPrefix,
                    ));
                    return false;
                }
                true
            }
            _ => true,
        }
    }

    pub(super) fn check_extern_crate(&mut self, extern_crate: &PsiNode<RsExternCrateItem>) {
        if self.check_extern_crate_self(extern_crate) {
            return;
        }
        self.check_duplicate_extern_crate(extern_crate);
    }

    fn check_extern_crate_self(&mut self, extern_crate: &PsiNode<RsExternCrateItem>) -> bool {
        let db = self.db;
        let node = extern_crate.syntax_node(db);
        if node.self_().is_none() {
            return false;
        }
        self.check_feature(
            CompilerFeature::extern_crate_self(),
            node_element(extern_crate, db),
            &RsBundle::message("extern.crate.self", &[]),
        );
        if node.alias().is_none() {
            // rustc reports "`extern crate self;` requires renaming", which is quite unclear
            self.create_error_annotation(
                &node_element(extern_crate, db),
                RsBundle::message("inspection.message.extern.crate.self.requires.as.name", &[]),
                Vec::new(),
            );
        }
        true
    }

    fn check_duplicate_extern_crate(&mut self, extern_crate: &PsiNode<RsExternCrateItem>) {
        let Some(scope) = extern_crate.parent(self.db) else {
            return;
        };
        let duplicates_map = self.duplicates_by_namespace(&scope, false);
        let Some(info) = duplicates_map.get(&AnyRsElement::from(extern_crate.clone())) else {
            return;
        };
        let key = extern_crate.node_key();
        let other_duplicates = info.elements.iter().filter(|it| it.node_key() != key);
        let error_code = if other_duplicates
            .clone()
            .any(|it| it.kind() == SyntaxKind::EXTERN_CRATE_ITEM)
        {
            RsErrorCode::E0259
        } else if other_duplicates
            .clone()
            .any(|it| it.kind() == SyntaxKind::USE_SPECK)
        {
            RsErrorCode::E0254
        } else {
            RsErrorCode::E0260
        };
        self.add(RsDiagnostic::duplicate_definition_error(
            key,
            info.namespace,
            info.name.clone(),
            &scope,
            error_code,
        ));
    }
}

fn is_self_import(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    path.syntax_node(db).self_().is_some()
        && path
            .parent(db)
            .and_then(|it| it.cast::<RsUseSpeck>())
            .is_some_and(|speck| speck.use_group(db).is_none())
}

fn is_use_speck_self_import(db: &RoverDb, speck: &PsiNode<RsUseSpeck>) -> bool {
    speck
        .path(db)
        .and_then(|path| path.reference_name(db))
        .as_deref()
        == Some("self")
        && speck.text(db) == "self"
}

fn can_be_reexported(
    db: &RoverDb,
    reexport_visibility: &RsVisibility,
    item: &AnyRsItemElement,
) -> bool {
    let item_visibility = item.visibility(db);
    if matches!(item_visibility, RsVisibility::Public) {
        return true;
    }
    match reexport_visibility {
        RsVisibility::Public => false,
        RsVisibility::Restricted(in_mod) => {
            let target_mod = match item_visibility {
                RsVisibility::Restricted(item_mod) => Some(item_mod),
                _ => item.containing_mod(db),
            };
            target_mod.is_some_and(|it| in_mod.super_mods(db).contains(&it))
        }
        RsVisibility::Private => {
            tracing::error!("a re-export cannot be private");
            true
        }
    }
}
