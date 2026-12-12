//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsExternCrateItem.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExternCrateItem;
use rover_syntax::literal::unescape_identifier;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{
    PsiElementPsiNodeExt, RsMandatoryReferenceElement, RsNamedElement, RsReferenceElement,
    RsReferenceElementBase, StubbedAttributeProperty,
};
use crate::resolve::ref_::{RsExternCrateReferenceImpl, RsReference};
use crate::stubs::stub_implementations::{RsExternCrateItemStub, RsStubNode};

impl RsReferenceElementBase for PsiNode<RsExternCrateItem> {
    /// The crate name identifier or `self`.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        let item = self.syntax_node(db);
        item.identifier().or_else(|| item.self_())
    }

    /// The crate name, from the stub when available.
    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        if let Some(name) = self.green_stub(db).and_then(|stub| stub.name.clone()) {
            return Some(name);
        }
        let name_element = self.reference_name_element(db)?;
        Some(SmolStr::new(unescape_identifier(name_element.text())))
    }
}

impl RsReferenceElement for PsiNode<RsExternCrateItem> {
    type Reference = dyn RsReference;

    fn reference(&self, _db: &RoverDb) -> Option<Box<dyn RsReference>> {
        Some(Box::new(RsExternCrateReferenceImpl::new(self.clone())))
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsExternCrateItem> {}

pub trait RsExternCrateItemExt {
    /// The alias of the crate, or its name.
    fn name_with_alias(&self, db: &RoverDb) -> SmolStr;

    /// Whether the item has the `#[macro_use]` attribute.
    fn has_macro_use(&self, db: &RoverDb) -> bool;

    fn icon(&self, db: &RoverDb, flags: u32) -> RsIcon;
}

impl RsExternCrateItemExt for PsiNode<RsExternCrateItem> {
    fn name_with_alias(&self, db: &RoverDb) -> SmolStr {
        self.alias(db)
            .and_then(|alias| alias.name(db))
            .or_else(|| RsReferenceElementBase::reference_name(self, db))
            .unwrap_or_default()
    }

    fn has_macro_use(&self, db: &RoverDb) -> bool {
        EXTERN_CRATE_HAS_MACRO_USE_PROP.get_by_psi(db, self)
    }

    fn icon(&self, _db: &RoverDb, _flags: u32) -> RsIcon {
        RsIcons::CRATE
    }
}

pub trait RsExternCrateItemRsStubNodeExt {
    /// The alias of an extern crate stub, or its name.
    fn name_with_alias(&self) -> Option<SmolStr>;
}

impl RsExternCrateItemRsStubNodeExt for RsStubNode<'_> {
    fn name_with_alias(&self) -> Option<SmolStr> {
        self.alias()
            .and_then(|alias| alias.name())
            .or_else(|| self.name())
            .map(SmolStr::new)
    }
}

pub static EXTERN_CRATE_HAS_MACRO_USE_PROP: StubbedAttributeProperty<RsExternCrateItem> =
    StubbedAttributeProperty::new(
        |db, attrs| attrs.has_attribute(db, "macro_use"),
        |db, attrs| attrs.has_attribute(db, "macro_use"),
        RsExternCrateItemStub::may_have_macro_use,
    );
