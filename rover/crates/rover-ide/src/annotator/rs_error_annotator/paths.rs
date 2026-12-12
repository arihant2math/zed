//! Errors of paths and the visibility of what they refer to.

use rover_base::bundle::RsBundle;
use rover_base::stdext::UtilsStrExt;
use rover_cargo::project::workspace::{Edition, PackageOrigin};
use rover_core::lang_core::compiler_feature::{CompilerFeature, FeatureState};
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsElement,
    RsFileNode, RsNode,
};
use rover_core::psi::ext::*;
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::resolve::ref_::RsReference;
use rover_core::stubs::common::RsMetaItemPsiOrStub;
use rover_core::stubs::index::RsModulesIndex;
use rover_core::stubs::stub_implementations::PathKind;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, RsErrorCode};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsEnumVariant, RsFunction, RsModDeclItem, RsNamedFieldDecl, RsPatBinding, RsPath, RsStructItem,
    RsUseGroup, RsUseSpeck, RsVis, RsVisRestriction,
};
use rover_syntax::red::SyntaxElement;
use smol_str::SmolStr;

use crate::fixes::convert_function_to_closure_fix::ConvertFunctionToClosureFix;
use crate::fixes::make_public_fix::MakePublicFix;
use crate::framework::annotator::{ide_fix, token_key};

use super::{Checker, has_kind, is_kind, node_element};

impl Checker<'_, '_> {
    pub(super) fn check_reference_is_public<R>(&mut self, ref_: &R, o: &impl RsElement)
    where
        R: RsReferenceElement,
    {
        let db = self.db;
        // Usages of private items in the debugger are not annotated
        let in_debugger = o
            .containing_file(db)
            .and_then(|file| file.as_code_fragment().map(|it| it.is_debugger_fragment()))
            .unwrap_or(false);
        if in_debugger {
            return;
        }
        let Some(reference) = ref_.reference(db) else {
            return;
        };
        let Some(highlighted_element) = ref_.reference_name_element(db) else {
            return;
        };
        let Some(reference_name) = ref_.reference_name(db) else {
            return;
        };
        let resolved = if ref_.kind() == SyntaxKind::STRUCT_LITERAL_FIELD {
            reference
                .multi_resolve(db)
                .iter()
                .find_map(Visible::from_element)
        } else {
            reference
                .resolve(db)
                .as_ref()
                .and_then(Visible::from_element)
        };
        let Some(resolved_element) = resolved else {
            return;
        };
        let Some(o_mod) = o.context_strict::<AnyRsMod>(db) else {
            return;
        };
        if resolved_element.is_visible_from(db, &o_mod) {
            return;
        }
        let within_one_crate = resolved_element.crate_root(db) == o.crate_root(db);
        let Some(element) = resolved_element.visibility_owner(db) else {
            return;
        };

        let highlighted = token_key(&highlighted_element);
        let diagnostic = if let Some(field) = element.cast::<RsNamedFieldDecl>() {
            let struct_name = field
                .ancestor_strict::<PsiNode<RsStructItem>>(db)
                .and_then(|it| it.crate_relative_path(db))
                .map(|it| it.strip_prefix("::").unwrap_or(&it).to_owned())
                .unwrap_or_default();
            let field_name = field.name(db);
            RsDiagnostic::new(
                highlighted,
                RsDiagnosticKind::StructFieldAccessError {
                    field_name: reference_name,
                    struct_name: struct_name.into(),
                    fix: MakePublicFix::create_if_compatible(
                        db,
                        &element,
                        field_name.as_deref(),
                        within_one_crate,
                    )
                    .map(ide_fix),
                },
            )
        } else if ref_.kind() == SyntaxKind::METHOD_CALL {
            RsDiagnostic::new(
                highlighted,
                RsDiagnosticKind::AccessError {
                    error_code: RsErrorCode::E0624,
                    item_type: SmolStr::new_static("Method"),
                    fix: MakePublicFix::create_if_compatible(
                        db,
                        &element,
                        Some(&reference_name),
                        within_one_crate,
                    )
                    .map(ide_fix),
                },
            )
        } else {
            let item_type = match AnyRsItemElement::from_psi_node(element.clone()) {
                Some(item) => item.item_kind_name(db).capitalized(),
                None => "Item".to_owned(),
            };
            RsDiagnostic::new(
                highlighted,
                RsDiagnosticKind::AccessError {
                    error_code: RsErrorCode::E0603,
                    item_type: item_type.into(),
                    fix: MakePublicFix::create_if_compatible(
                        db,
                        &element,
                        Some(&reference_name),
                        within_one_crate,
                    )
                    .map(ide_fix),
                },
            )
        };
        self.add(diagnostic);
    }

    pub(super) fn check_unstable_attribute<R>(&mut self, ref_: &R)
    where
        R: RsReferenceElement,
    {
        let db = self.db;
        let Some(start_element) = ref_
            .reference_name_element(db)
            .filter(|it| it.kind() == SyntaxKind::IDENTIFIER.raw())
        else {
            return;
        };
        if ref_.containing_crate(db).origin() == PackageOrigin::Stdlib {
            return;
        }
        let Some(element) = ref_
            .reference(db)
            .and_then(|it| it.resolve(db))
            .and_then(|it| it.cast::<AnyRsOuterAttributeOwner>())
        else {
            return;
        };
        for attr in element.query_attributes(db).unstable_attributes(db) {
            let Some(meta_items) = attr.meta_item_args(db).map(|it| it.meta_item_list(db)) else {
                continue;
            };
            let single_value = |name: &str| {
                let mut matching = meta_items
                    .iter()
                    .filter(|it| it.name(db).as_deref() == Some(name));
                match (matching.next(), matching.next()) {
                    (Some(item), None) => item.value(db),
                    _ => None,
                }
            };
            let Some(feature_name) = single_value("feature") else {
                continue;
            };
            let reason_suffix = single_value("reason")
                .map(|reason| format!(": {reason}"))
                .unwrap_or_default();
            let feature = CompilerFeature::find(&feature_name)
                .cloned()
                .unwrap_or_else(|| {
                    CompilerFeature::new(feature_name.as_str().into(), FeatureState::Active, None)
                });
            let message = RsBundle::message(
                "inspection.message.unstable",
                &[&feature_name, &reason_suffix],
            );
            self.check_feature_range(
                &feature,
                SyntaxElement::Token(start_element.clone()),
                None,
                message,
                Vec::new(),
            );
        }
    }

    pub(super) fn check_path(&mut self, path: &PsiNode<RsPath>) {
        let db = self.db;
        if path.is_inside_doc_link(db) {
            return;
        }
        if !self.check_self_import(path) {
            return;
        }
        if !self.check_capture_variable_from_outer_function(path) {
            return;
        }

        let node = path.syntax_node(db);
        let qualifier = path.path(db);
        if qualifier
            .as_ref()
            .is_none_or(|it| is_valid_self_super_prefix(db, it))
            && !is_valid_self_super_prefix(db, path)
        {
            let Some(element) = path.reference_name_element(db) else {
                return;
            };
            self.create_error_annotation(
                &SyntaxElement::Token(element),
                RsBundle::message(
                    "inspection.message.invalid.path.self.super.are.allowed.only.at.beginning",
                    &[],
                ),
                Vec::new(),
            );
            return;
        }

        let parent = path.parent(db);
        if node.self_().is_some()
            && !is_kind(parent.as_ref(), SyntaxKind::PATH)
            && !is_kind(parent.as_ref(), SyntaxKind::USE_SPECK)
            && !is_kind(parent.as_ref(), SyntaxKind::VIS_RESTRICTION)
        {
            let Some(function) = path.ancestor_strict::<PsiNode<RsFunction>>(db) else {
                self.create_error_annotation(
                    &node_element(path, db),
                    RsBundle::message(
                        "inspection.message.self.value.not.available.in.this.context",
                        &[],
                    ),
                    Vec::new(),
                );
                return;
            };

            if function.self_parameter(db).is_none() {
                self.add(RsDiagnostic::new(
                    path.node_key(),
                    RsDiagnosticKind::SelfInStaticMethodError { function },
                ));
            }
        }

        let crate_ = node.crate_();
        let use_speck = path.ancestor_strict::<PsiNode<RsUseSpeck>>(db);
        let edition = path.edition(db);

        // `pub(crate)` should be annotated
        if let Some(crate_) = crate_
            && (qualifier.is_some()
                || path
                    .ancestor_strict::<PsiNode<RsVisRestriction>>(db)
                    .is_none())
        {
            if qualifier.is_some()
                || use_speck
                    .as_ref()
                    .is_some_and(|it| it.qualifier(db).is_some())
            {
                self.add(RsDiagnostic::new(
                    token_key(&crate_),
                    RsDiagnosticKind::UndeclaredTypeOrModule,
                ));
            } else if edition == Some(Edition::Edition2015) {
                self.check_feature(
                    CompilerFeature::crate_in_paths(),
                    SyntaxElement::Token(crate_),
                    &RsBundle::message("crate.in.paths", &[]),
                );
            }
        }

        self.check_reference_is_public(path, path);
        self.check_unstable_attribute(path);
    }

    fn check_capture_variable_from_outer_function(&mut self, path: &PsiNode<RsPath>) -> bool {
        let db = self.db;
        if path.has_colon_colon(db) || is_kind(path.parent(db).as_ref(), SyntaxKind::PATH) {
            return true;
        }
        let Some(declaration) = path
            .reference(db)
            .and_then(|it| it.resolve(db))
            .and_then(|it| it.cast::<PsiNode<RsPatBinding>>())
        else {
            return true;
        };
        let Some(AnyRsFunctionOrLambda::Function(inner_function)) =
            path.ancestor_strict::<AnyRsFunctionOrLambda>(db)
        else {
            return true;
        };
        let Some(function) = declaration.ancestor_strict::<AnyRsFunctionOrLambda>(db) else {
            return true;
        };
        if function.node_key() == inner_function.node_key()
            || !function.is_ancestor_of(db, &inner_function)
        {
            return true;
        }
        let fix = (|| {
            if inner_function
                .ancestor_strict::<AnyRsFunctionOrLambda>(db)
                .as_ref()
                != Some(&function)
            {
                return None;
            }
            if inner_function.type_parameter_list(db).is_some() {
                return None;
            }
            if !is_kind(inner_function.parent(db).as_ref(), SyntaxKind::BLOCK) {
                return None;
            }
            Some(ide_fix(ConvertFunctionToClosureFix::new(
                inner_function.clone(),
            )))
        })();
        self.add(RsDiagnostic::new(
            path.node_key(),
            RsDiagnosticKind::CannotCaptureDynamicEnvironment { fix },
        ));
        false
    }

    pub(super) fn check_vis(&mut self, vis: &PsiNode<RsVis>) {
        let db = self.db;
        let parent = vis.parent(db);
        if is_kind(parent.as_ref(), SyntaxKind::IMPL_ITEM)
            || is_kind(parent.as_ref(), SyntaxKind::FOREIGN_MOD_ITEM)
            || is_kind(parent.as_ref(), SyntaxKind::ENUM_VARIANT)
            || is_in_trait(db, vis)
            || is_in_trait_impl(db, vis)
            || is_in_enum_variant_field(db, vis)
        {
            self.add(RsDiagnostic::new(
                vis.node_key(),
                RsDiagnosticKind::UnnecessaryVisibilityQualifierError {
                    element: vis.clone(),
                },
            ));
        }
    }

    pub(super) fn check_vis_restriction(&mut self, vis_restriction: &PsiNode<RsVisRestriction>) {
        let db = self.db;
        let Some(path) = vis_restriction.path(db) else {
            return;
        };
        let has_in = vis_restriction.syntax_node(db).in_().is_some();
        // pub(foo) or pub(super::bar)
        if !has_in && (path.path(db).is_some() || path.path_kind(db) == PathKind::Identifier) {
            self.add(RsDiagnostic::incorrect_visibility_restriction(
                db,
                vis_restriction.clone(),
            ));
        }
        if has_in {
            let Some(restricted_mod) = path.reference(db).and_then(|it| it.resolve(db)) else {
                return;
            };
            let Some(item_mod) = vis_restriction.containing_mod(db) else {
                return;
            };
            let is_super_mod = restricted_mod
                .cast::<AnyRsMod>()
                .is_some_and(|it| item_mod.super_mods(db).contains(&it));
            if !is_super_mod {
                self.add(RsDiagnostic::new(
                    path.node_key(),
                    RsDiagnosticKind::VisibilityRestrictionMustBeAncestorModule,
                ));
            }
        }
    }
}

fn is_valid_self_super_prefix(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
    let node = path.syntax_node(db);
    if node.self_().is_none() && node.super_().is_none() {
        return true;
    }
    if node.path().is_none() && node.coloncolon().is_some() {
        return false;
    }
    if node.self_().is_some()
        && node.path().is_some()
        && path.ancestor_strict::<PsiNode<RsUseGroup>>(db).is_none()
    {
        return false;
    }
    if node.super_().is_some() {
        let Some(qualifier) = node.path() else {
            return true;
        };
        return qualifier.self_().is_some() || qualifier.super_().is_some();
    }
    true
}

/// An element that has a visibility, IntelliJ-Rust's `RsVisible`.
enum Visible {
    Item(AnyRsItemElement),
    Field(AnyRsFieldDecl),
    EnumVariant(PsiNode<RsEnumVariant>),
    Mod(AnyRsMod),
}

impl Visible {
    fn from_element(element: &AnyRsElement) -> Option<Visible> {
        if let Some(item) = element.cast::<AnyRsItemElement>() {
            return Some(Visible::Item(item));
        }
        if let Some(field) = element.cast::<AnyRsFieldDecl>() {
            return Some(Visible::Field(field));
        }
        if let Some(variant) = element.cast::<PsiNode<RsEnumVariant>>() {
            return Some(Visible::EnumVariant(variant));
        }
        element.cast::<AnyRsMod>().map(Visible::Mod)
    }

    fn psi(&self) -> PsiNode<RsNode> {
        match self {
            Visible::Item(it) => it.psi(),
            Visible::Field(it) => it.psi(),
            Visible::EnumVariant(it) => it.psi(),
            Visible::Mod(it) => it.psi(),
        }
    }

    fn is_visible_from(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool {
        match self {
            Visible::Item(it) => it.is_visible_from(db, mod_),
            Visible::Field(it) => it.is_visible_from(db, mod_),
            Visible::EnumVariant(it) => it.is_visible_from(db, mod_),
            Visible::Mod(it) => it.is_visible_from(db, mod_),
        }
    }

    fn crate_root(&self, db: &RoverDb) -> Option<AnyRsMod> {
        match self {
            Visible::Item(it) => it.crate_root(db),
            Visible::Field(it) => it.crate_root(db),
            Visible::EnumVariant(it) => it.crate_root(db),
            Visible::Mod(it) => it.crate_root(db),
        }
    }

    /// The element whose visibility modifier controls the visibility: the element itself, or
    /// the declaration of a file module.
    fn visibility_owner(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        match self {
            Visible::Mod(AnyRsMod::File(file)) => file_declaration(db, file).map(|it| it.upcast()),
            _ => Some(self.psi()),
        }
    }
}

/// The `mod` declaration of the file, IntelliJ-Rust's `RsFile.declaration`.
fn file_declaration(db: &RoverDb, file: &PsiNode<RsFileNode>) -> Option<PsiNode<RsModDeclItem>> {
    let RsFileBase::File(original) = RsFile::new(file.clone()).original_file(db) else {
        return None;
    };
    if original.psi_node().is_crate_root(db) {
        return None;
    }
    RsModulesIndex::get_declarations_for(db, &original)
        .into_iter()
        .next()
}

fn is_in_trait(db: &RoverDb, vis: &PsiNode<RsVis>) -> bool {
    vis.parent(db)
        .and_then(AnyRsAbstractable::from_psi_node)
        .is_some_and(|it| matches!(it.owner(db), RsAbstractableOwner::Trait(_)))
}

fn is_in_trait_impl(db: &RoverDb, vis: &PsiNode<RsVis>) -> bool {
    vis.parent(db)
        .and_then(AnyRsAbstractable::from_psi_node)
        .is_some_and(|it| it.owner(db).is_trait_impl())
}

fn is_in_enum_variant_field(db: &RoverDb, vis: &PsiNode<RsVis>) -> bool {
    let Some(field) = vis.parent(db) else {
        return false;
    };
    if !has_kind(&field, SyntaxKind::NAMED_FIELD_DECL)
        && !has_kind(&field, SyntaxKind::TUPLE_FIELD_DECL)
    {
        return false;
    }
    is_kind(
        field.parent(db).and_then(|it| it.parent(db)).as_ref(),
        SyntaxKind::ENUM_VARIANT,
    )
}
