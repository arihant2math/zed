//! Errors of module and macro items, type aliases and their generic parameters.

use rover_base::bundle::RsBundle;
use rover_core::lang_core::compiler_feature::{CompilerFeature, FeatureAvailability};
use rover_core::psi::element::{PsiNode, RsElement};
use rover_core::psi::ext::*;
use rover_core::utils::rs_diagnostic::RsDiagnostic;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsMacro2, RsModDeclItem, RsTypeAlias};
use rover_syntax::red::SyntaxElement;

use crate::fixes::add_module_file_fix::AddModuleFileFix;
use crate::framework::annotator::ide_fix;

use super::{Checker, node_element};

impl Checker<'_, '_> {
    pub(super) fn check_macro2(&mut self, macro_: &PsiNode<RsMacro2>) {
        let Some(macro_kw) = macro_.syntax_node(self.db).macro_kw() else {
            return;
        };
        self.check_feature(
            CompilerFeature::decl_macro(),
            SyntaxElement::Token(macro_kw),
            &RsBundle::message("macro", &[]),
        );
    }

    pub(super) fn check_mod_decl(&mut self, mod_decl: &PsiNode<RsModDeclItem>) {
        let db = self.db;
        self.check_duplicates_in_context(mod_decl);
        let path_attribute = mod_decl.path_attribute(db);

        // Mods inside blocks require explicit path attribute
        // https://github.com/rust-lang/rust/pull/31534
        if mod_decl.is_local(db) && path_attribute.is_none() {
            let message = RsBundle::message(
                "inspection.message.cannot.declare.non.inline.module.inside.block.unless.it.has.path.attribute",
                &[],
            );
            self.create_error_annotation(&node_element(mod_decl, db), message, Vec::new());
            return;
        }

        let owns_directory = mod_decl
            .containing_mod(db)
            .is_some_and(|it| it.owns_directory(db));
        if !owns_directory && path_attribute.is_none() {
            let feature = CompilerFeature::non_modrs_mods();
            let availability = feature.availability(db, mod_decl);
            if matches!(
                availability,
                FeatureAvailability::NotAvailable | FeatureAvailability::CanBeAdded
            ) {
                // There is no warning if there is no Cargo project associated with the current
                // module: without it, we can't know for sure that a module is not a directory
                // owner.
                if mod_decl.cargo_workspace(db).is_some() {
                    let add_module = AddModuleFileFix::create_fixes(db, mod_decl, true)
                        .into_iter()
                        .map(ide_fix)
                        .collect();
                    self.check_feature_with_fixes(
                        feature,
                        node_element(mod_decl, db),
                        &RsBundle::message("mod.statements.in.non.mod.rs.files", &[]),
                        add_module,
                        Vec::new(),
                    );
                }
                return;
            }
        }

        let resolved = mod_decl.reference(db).and_then(|it| it.resolve(db));
        if resolved.is_none() && mod_decl.syntax_node(db).semicolon().is_some() {
            self.add(RsDiagnostic::module_not_found(db, mod_decl.clone()));
        }
    }

    pub(super) fn check_type_alias(&mut self, ta: &PsiNode<RsTypeAlias>) {
        let db = self.db;
        let node = ta.syntax_node(db);
        match ta.owner(db) {
            RsAbstractableOwner::Trait(_) => {
                if let Some(type_reference) = node.type_reference() {
                    self.check_feature(
                        CompilerFeature::associated_type_defaults(),
                        SyntaxElement::Node(type_reference.syntax().clone()),
                        &RsBundle::message("associated.type.defaults", &[]),
                    );
                }
                self.check_generic_associated_types(ta);
            }
            RsAbstractableOwner::Impl { is_inherent, .. } => {
                if is_inherent {
                    self.check_feature(
                        CompilerFeature::inherent_associated_types(),
                        node_element(ta, db),
                        &RsBundle::message("inherent.associated.types", &[]),
                    );
                }
                self.check_generic_associated_types(ta);
            }
            RsAbstractableOwner::Foreign => {
                self.check_feature(
                    CompilerFeature::extern_types(),
                    node_element(ta, db),
                    &RsBundle::message("extern.types", &[]),
                );
            }
            RsAbstractableOwner::Free => {}
        }

        self.check_duplicates_in_context(ta);
    }

    fn check_generic_associated_types(&mut self, ta: &PsiNode<RsTypeAlias>) {
        let db = self.db;
        if let Some(type_parameter_list) = ta.type_parameter_list(db)
            && !type_parameter_list
                .get_generic_parameters(db, true, true, true)
                .is_empty()
        {
            self.check_feature(
                CompilerFeature::generic_associated_types(),
                node_element(&type_parameter_list, db),
                &RsBundle::message("generic.associated.types", &[]),
            );
        }
        for where_clause in ta.syntax_node(db).where_clause_list() {
            self.check_feature(
                CompilerFeature::generic_associated_types(),
                SyntaxElement::Node(where_clause.syntax().clone()),
                &RsBundle::message("where.clauses.on.associated.types", &[]),
            );
        }
    }
}
