//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsModDeclItem.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_base::ids::FileId;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlock, RsModDeclItem};
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::{PsiElement, PsiNode, RsElement};
use crate::psi::ext::{
    RsDocAndAttributeOwnerExt, RsMandatoryReferenceElement, RsMod, RsNamedElement,
    RsReferenceElement, RsReferenceElementBase, RsVisibilityRsVisibilityOwnerExt,
    StubbedAttributeProperty,
};
use crate::resolve::ref_::{RsModReferenceImpl, RsReference};
use crate::stubs::stub_implementations::RsModDeclItemStub;

impl RsReferenceElementBase for PsiNode<RsModDeclItem> {
    /// The name identifier.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        self.syntax_node(db).identifier()
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        self.name(db)
    }
}

impl RsReferenceElement for PsiNode<RsModDeclItem> {
    type Reference = dyn RsReference;

    /// The reference to the module file.
    fn reference(&self, _db: &RoverDb) -> Option<Box<dyn RsReference>> {
        Some(Box::new(RsModReferenceImpl::new(self.clone())))
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsModDeclItem> {}

pub trait RsModDeclItemExt {
    /// The file of the declared module, created at the first implicit path if it does not
    /// exist.
    fn get_or_create_module_file(&self, db: &RoverDb) -> Option<FileId>;

    /// Whether the declaration is inside a block.
    fn is_local(&self, db: &RoverDb) -> bool;

    /// The value of the `#[path]` attribute.
    fn path_attribute(&self, db: &RoverDb) -> Option<String>;

    /// Whether the declaration has the `#[macro_use]` attribute.
    fn has_macro_use(&self, db: &RoverDb) -> bool;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsModDeclItemExt for PsiNode<RsModDeclItem> {
    fn get_or_create_module_file(&self, db: &RoverDb) -> Option<FileId> {
        let existing = self
            .reference(db)
            .and_then(|reference| reference.resolve(db))
            .and_then(|resolved| resolved.containing_file(db))
            .and_then(|file| file.psi().file_id());
        if existing.is_some() {
            return existing;
        }
        let file_name = implicit_paths(db, self).into_iter().next()?;
        let directory = self.containing_mod(db)?.get_owned_directory(db, true)?;
        db.vfs().write_file(&directory.join(&file_name), "").ok()
    }

    fn is_local(&self, db: &RoverDb) -> bool {
        self.ancestor_strict::<PsiNode<RsBlock>>(db).is_some()
    }

    fn path_attribute(&self, db: &RoverDb) -> Option<String> {
        self.query_attributes(db)
            .lookup_string_value_for_key(db, "path")
    }

    fn has_macro_use(&self, db: &RoverDb) -> bool {
        MOD_DECL_HAS_MACRO_USE_PROP.get_by_psi(db, self)
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        self.icon_with_visibility(db, flags, RsIcons::MODULE)
    }
}

/// The paths of the module file relative to the directory of the parent module: `name.rs`
/// and `name/mod.rs`, none for local declarations.
fn implicit_paths(db: &RoverDb, decl: &PsiNode<RsModDeclItem>) -> Vec<String> {
    let Some(name) = decl.name(db) else {
        return Vec::new();
    };
    if decl.is_local(db) {
        Vec::new()
    } else {
        vec![format!("{name}.rs"), format!("{name}/mod.rs")]
    }
}

pub static MOD_DECL_HAS_MACRO_USE_PROP: StubbedAttributeProperty<RsModDeclItem> =
    StubbedAttributeProperty::new(
        |db, attrs| attrs.has_attribute(db, "macro_use"),
        |db, attrs| attrs.has_attribute(db, "macro_use"),
        RsModDeclItemStub::may_have_macro_use,
    );
