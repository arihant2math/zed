//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMacro.kt

use std::sync::Arc;

use rover_base::mod_tracker::AtomicModificationCounter;
use rover_base::stdext::HashCode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMacro, RsMacroBody, RsMetaItem};
use rover_syntax::literal::MacroBraces;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::{PsiNode, RsNode};
use crate::psi::ext::{
    QueryAttributes, RsMacroDefinitionBase, RsModificationTrackerOwner, StubbedAttributeProperty,
};
use crate::stubs::common::RsMetaItemPsiOrStub;
use crate::stubs::stub_implementations::{RsMacroStub, RsStubNode};

impl RsModificationTrackerOwner for PsiNode<RsMacro> {
    fn modification_tracker(&self, db: &RoverDb) -> Arc<AtomicModificationCounter> {
        todo!()
    }

    /// Increments the local counter and forces the Rust structure modification tracker to be
    /// incremented as well.
    fn inc_modification_count(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        todo!()
    }
}

impl RsMacroDefinitionBase for PsiNode<RsMacro> {
    fn macro_body_stubbed(&self, db: &RoverDb) -> Option<PsiNode<RsMacroBody>> {
        todo!()
    }

    fn body_hash(&self, db: &RoverDb) -> Option<HashCode> {
        todo!()
    }

    fn has_rustc_builtin_macro(&self, db: &RoverDb) -> bool {
        HAS_RUSTC_BUILTIN_MACRO_PROP.get_by_psi(db, self)
    }

    fn preferred_braces(&self, db: &RoverDb) -> MacroBraces {
        todo!()
    }
}

pub trait RsMacroExt {
    /// The `macro_rules` identifier of `macro_rules! foo {}`.
    fn macro_rules(&self, db: &RoverDb) -> SyntaxToken;

    fn macro_body(&self, db: &RoverDb) -> Option<PsiNode<RsMacroBody>>;

    /// Whether the macro has the `#[macro_export]` attribute.
    fn has_macro_export(&self, db: &RoverDb) -> bool;

    /// Whether the macro has the `#[rustc_doc_only_macro]` attribute.
    fn is_rustc_doc_only_macro(&self, db: &RoverDb) -> bool;
}

impl RsMacroExt for PsiNode<RsMacro> {
    fn macro_rules(&self, db: &RoverDb) -> SyntaxToken {
        todo!()
    }

    fn macro_body(&self, db: &RoverDb) -> Option<PsiNode<RsMacroBody>> {
        todo!()
    }

    fn has_macro_export(&self, db: &RoverDb) -> bool {
        HAS_MACRO_EXPORT_PROP.get_by_psi(db, self)
    }

    fn is_rustc_doc_only_macro(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

pub static HAS_MACRO_EXPORT_PROP: StubbedAttributeProperty<RsMacro> = StubbedAttributeProperty::new(
    has_macro_export_psi,
    has_macro_export_stub,
    RsMacroStub::may_have_macro_export,
);

pub static HAS_MACRO_EXPORT_LOCAL_INNER_MACROS_PROP: StubbedAttributeProperty<RsMacro> =
    StubbedAttributeProperty::new(
        has_macro_export_local_inner_macros_psi,
        has_macro_export_local_inner_macros_stub,
        RsMacroStub::may_have_macro_export_local_inner_macros,
    );

pub static HAS_RUSTC_BUILTIN_MACRO_PROP: StubbedAttributeProperty<RsMacro> =
    StubbedAttributeProperty::new(
        has_rustc_builtin_macro_psi,
        has_rustc_builtin_macro_stub,
        RsMacroStub::may_have_rustc_builtin_macro,
    );

fn has_macro_export_psi(db: &RoverDb, attrs: &QueryAttributes<PsiNode<RsMetaItem>>) -> bool {
    attrs.has_macro_export(db)
}

fn has_macro_export_stub(db: &RoverDb, attrs: &QueryAttributes<RsStubNode<'_>>) -> bool {
    attrs.has_macro_export(db)
}

fn has_macro_export_local_inner_macros_psi(
    db: &RoverDb,
    attrs: &QueryAttributes<PsiNode<RsMetaItem>>,
) -> bool {
    attrs.has_macro_export_local_inner_macros(db)
}

fn has_macro_export_local_inner_macros_stub(
    db: &RoverDb,
    attrs: &QueryAttributes<RsStubNode<'_>>,
) -> bool {
    attrs.has_macro_export_local_inner_macros(db)
}

pub(crate) fn has_rustc_builtin_macro_psi(
    db: &RoverDb,
    attrs: &QueryAttributes<PsiNode<RsMetaItem>>,
) -> bool {
    attrs.has_rustc_builtin_macro(db)
}

pub(crate) fn has_rustc_builtin_macro_stub(
    db: &RoverDb,
    attrs: &QueryAttributes<RsStubNode<'_>>,
) -> bool {
    attrs.has_rustc_builtin_macro(db)
}

pub trait RsMacroQueryAttributesExt {
    /// `#[macro_export]`
    fn has_macro_export(&self, db: &RoverDb) -> bool;

    /// `#[macro_export(local_inner_macros)]`
    fn has_macro_export_local_inner_macros(&self, db: &RoverDb) -> bool;

    /// `#[rustc_builtin_macro]`
    fn has_rustc_builtin_macro(&self, db: &RoverDb) -> bool;

    /// `#[rustc_doc_only_macro]`
    fn is_rustc_doc_only_macro(&self, db: &RoverDb) -> bool;
}

impl<T: RsMetaItemPsiOrStub + Clone> RsMacroQueryAttributesExt for QueryAttributes<T> {
    fn has_macro_export(&self, db: &RoverDb) -> bool {
        self.has_attribute(db, "macro_export")
    }

    fn has_macro_export_local_inner_macros(&self, db: &RoverDb) -> bool {
        self.has_attribute_with_arg(db, "macro_export", "local_inner_macros")
    }

    fn has_rustc_builtin_macro(&self, db: &RoverDb) -> bool {
        self.has_attribute(db, "rustc_builtin_macro")
    }

    fn is_rustc_doc_only_macro(&self, db: &RoverDb) -> bool {
        self.has_attribute(db, "rustc_doc_only_macro")
    }
}
