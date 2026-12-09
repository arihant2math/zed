//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsModDeclItem.kt

use rover_base::icons::RsIcon;
use rover_base::ids::FileId;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsModDeclItem;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{
    RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase,
    StubbedAttributeProperty,
};
use crate::resolve::ref_::RsReference;
use crate::stubs::stub_implementations::RsModDeclItemStub;

impl RsReferenceElementBase for PsiNode<RsModDeclItem> {
    /// The name identifier.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}

impl RsReferenceElement for PsiNode<RsModDeclItem> {
    type Reference = dyn RsReference;

    /// The reference to the module file.
    fn reference(&self, db: &RoverDb) -> Option<Box<dyn RsReference>> {
        todo!()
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
        todo!()
    }

    fn is_local(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn path_attribute(&self, db: &RoverDb) -> Option<String> {
        todo!()
    }

    fn has_macro_use(&self, db: &RoverDb) -> bool {
        MOD_DECL_HAS_MACRO_USE_PROP.get_by_psi(db, self)
    }

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon {
        todo!()
    }
}

/// The paths of the module file relative to the directory of the parent module: `name.rs`
/// and `name/mod.rs`, none for local declarations.
fn implicit_paths(db: &RoverDb, decl: &PsiNode<RsModDeclItem>) -> Vec<String> {
    todo!()
}

pub static MOD_DECL_HAS_MACRO_USE_PROP: StubbedAttributeProperty<RsModDeclItem> =
    StubbedAttributeProperty::new(
        |db, attrs| attrs.has_attribute(db, "macro_use"),
        |db, attrs| attrs.has_attribute(db, "macro_use"),
        RsModDeclItemStub::may_have_macro_use,
    );
