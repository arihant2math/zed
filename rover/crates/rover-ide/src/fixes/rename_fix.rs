//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RenameFix.kt

use rover_base::bundle::RsBundle;
use std::sync::Arc;

use rover_core::psi::element::{AnyRsElement, AnyRsNamedElement};
use rover_core::psi::ext::RsReferenceElement;
use rover_core::psi::rs_psi_impl_util::SearchScope;
use rover_db::GlobalSearchScope;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::refactoring::{AllRenames, RenameTarget, RsRenameProcessor, UsageInfo};

/// Renames an element, or the module a `mod` declaration declares, with the rename refactoring.
#[derive(Debug, Clone)]
pub struct RenameFix {
    element: AnyRsNamedElement,
    new_name: String,
    fix_name: String,
}

impl RenameFix {
    /// `fix_name` is the text of the fix, see [`RenameFix::default_fix_name`].
    pub fn new(element: AnyRsNamedElement, new_name: String, fix_name: String) -> RenameFix {
        RenameFix {
            element,
            new_name,
            fix_name,
        }
    }

    /// "Rename to `new_name`".
    pub fn default_fix_name(new_name: &str) -> String {
        RsBundle::message("intention.name.rename.to", &[&new_name])
    }

    pub fn new_name(&self) -> &str {
        &self.new_name
    }
}

impl RsQuickFixBase for RenameFix {
    type Element = AnyRsNamedElement;

    fn element(&self) -> &AnyRsNamedElement {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.rename.element", &[])
    }

    fn text(&self) -> String {
        self.fix_name.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsNamedElement) {
        let db = ctx.db;
        let target = match element {
            AnyRsNamedElement::ModDeclItem(mod_decl) => mod_decl
                .reference(db)
                .and_then(|reference| reference.resolve(db)),
            _ => None,
        }
        .unwrap_or_else(|| AnyRsElement::from(element.clone()));
        let target = RenameTarget::Element(target);

        let processor = RsRenameProcessor;
        let mut all_renames = AllRenames::new();
        all_renames.insert(target.clone(), self.new_name.clone());
        processor.prepare_renaming(db, &target, &self.new_name, &mut all_renames);

        let scope = SearchScope::Global(GlobalSearchScope::Project);
        for (renamed, new_name) in &all_renames {
            let usages: Vec<UsageInfo> = processor
                .find_references(db, renamed, &scope, false)
                .into_iter()
                .map(|reference| UsageInfo::from_reference(db, Arc::clone(&reference)))
                .collect();
            if let Err(error) =
                processor.rename_element(db, &mut ctx.transaction, renamed, new_name, &usages)
            {
                tracing::error!("cannot rename the element to `{new_name}`: {error}");
                return;
            }
        }
    }
}
