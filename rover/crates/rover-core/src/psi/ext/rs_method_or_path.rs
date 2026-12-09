//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMethodOrPath.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsAssocTypeBinding, RsLifetime, RsMethodCall, RsPath, RsTypeArgumentList, RsTypeReference,
};

use crate::psi::element::{AnyRsElement, PsiNode, RsElement};
use crate::psi::ext::RsTypeArgumentListExt;

/// A path or a method call: an element that can have generic arguments.
pub trait RsMethodOrPath: RsElement {
    fn type_argument_list(&self, db: &RoverDb) -> Option<PsiNode<RsTypeArgumentList>>;
}

any_rs_enum! {
    $ dispatch_method_or_path;
    /// An IntelliJ-Rust `RsMethodOrPath`.
    AnyRsMethodOrPath {
        Path(RsPath) = PATH,
        MethodCall(RsMethodCall) = METHOD_CALL,
    }
}

impl RsMethodOrPath for PsiNode<RsPath> {
    fn type_argument_list(&self, db: &RoverDb) -> Option<PsiNode<RsTypeArgumentList>> {
        PsiNode::<RsPath>::type_argument_list(self, db)
    }
}

impl RsMethodOrPath for PsiNode<RsMethodCall> {
    fn type_argument_list(&self, db: &RoverDb) -> Option<PsiNode<RsTypeArgumentList>> {
        self.syntax_node(db).type_argument_list().map(PsiNode::new)
    }
}

impl RsMethodOrPath for AnyRsMethodOrPath {
    fn type_argument_list(&self, db: &RoverDb) -> Option<PsiNode<RsTypeArgumentList>> {
        dispatch_method_or_path!(self, |it| RsMethodOrPath::type_argument_list(it, db))
    }
}

pub trait RsMethodOrPathExt: RsMethodOrPath {
    fn lifetime_arguments(&self, db: &RoverDb) -> Vec<PsiNode<RsLifetime>> {
        self.type_argument_list(db)
            .map(|list| list.lifetime_arguments(db))
            .unwrap_or_default()
    }

    fn type_arguments(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeReference>> {
        self.type_argument_list(db)
            .map(|list| list.type_arguments(db))
            .unwrap_or_default()
    }

    fn const_arguments(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.type_argument_list(db)
            .map(|list| list.const_arguments(db))
            .unwrap_or_default()
    }

    fn assoc_type_bindings(&self, db: &RoverDb) -> Vec<PsiNode<RsAssocTypeBinding>> {
        self.type_argument_list(db)
            .map(|list| list.assoc_type_binding_list(db))
            .unwrap_or_default()
    }

    fn get_generic_arguments(
        &self,
        db: &RoverDb,
        include_lifetimes: bool,
        include_types: bool,
        include_consts: bool,
        include_assoc_bindings: bool,
    ) -> Vec<AnyRsElement> {
        self.type_argument_list(db)
            .map(|list| {
                list.get_generic_arguments(
                    db,
                    include_lifetimes,
                    include_types,
                    include_consts,
                    include_assoc_bindings,
                )
            })
            .unwrap_or_default()
    }
}

impl<T: RsMethodOrPath + ?Sized> RsMethodOrPathExt for T {}
