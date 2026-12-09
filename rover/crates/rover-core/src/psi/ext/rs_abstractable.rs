//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsAbstractable.kt

use rover_base::icons::RsIcon;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsConstant, RsFunction, RsImplItem, RsTraitItem, RsTypeAlias,
};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{
    PsiElementExt, RsDocAndAttributeOwner, RsFunctionExt, RsNameIdentifierOwner, RsNamedElement,
    RsTraitItemExt, RsTraitOrImpl, RsTraitOrImplExt, RsTraitRefExt, RsVisibility, RsVisible,
};
use crate::types::extensions::ExtensionsRsTypeReferenceExt;
use crate::types::infer::TypeInferenceWalkerRsFunctionExt;
use crate::types::ty::{Ty, TypeVisitable, TypeVisitor};

/// An associated item: a function, a constant or a type alias, which can be abstract in
/// traits.
pub trait RsAbstractable: RsNameIdentifierOwner + RsVisible + RsDocAndAttributeOwner {
    fn is_abstract(&self, db: &RoverDb) -> bool;

    /// The icon of the item. Without `allow_name_resolution`, the owner is determined
    /// syntactically.
    fn icon(&self, db: &RoverDb, flags: u32, allow_name_resolution: bool) -> RsIcon;
}

any_rs_enum! {
    $ dispatch_abstractable;
    /// An IntelliJ-Rust `RsAbstractable`.
    AnyRsAbstractable {
        Constant(RsConstant) = CONSTANT,
        Function(RsFunction) = FUNCTION,
        TypeAlias(RsTypeAlias) = TYPE_ALIAS,
    }
}

impl RsNamedElement for AnyRsAbstractable {
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        dispatch_abstractable!(self, |it| it.name(db))
    }

    fn set_name(&self, db: &RoverDb, editor: &mut SyntaxEditor, name: &str) {
        dispatch_abstractable!(self, |it| it.set_name(db, editor, name))
    }
}

impl RsNameIdentifierOwner for AnyRsAbstractable {
    fn name_identifier(&self, db: &RoverDb) -> Option<SyntaxToken> {
        dispatch_abstractable!(self, |it| it.name_identifier(db))
    }
}

impl RsVisible for AnyRsAbstractable {
    fn visibility(&self, db: &RoverDb) -> RsVisibility {
        dispatch_abstractable!(self, |it| it.visibility(db))
    }

    fn is_public(&self, db: &RoverDb) -> bool {
        dispatch_abstractable!(self, |it| it.is_public(db))
    }
}

impl RsDocAndAttributeOwner for AnyRsAbstractable {}

impl RsAbstractable for AnyRsAbstractable {
    fn is_abstract(&self, db: &RoverDb) -> bool {
        dispatch_abstractable!(self, |it| it.is_abstract(db))
    }

    fn icon(&self, db: &RoverDb, flags: u32, allow_name_resolution: bool) -> RsIcon {
        dispatch_abstractable!(self, |it| it.icon(db, flags, allow_name_resolution))
    }
}

/// Where an associated item is declared.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsAbstractableOwner {
    Free,
    Foreign,
    Trait(PsiNode<RsTraitItem>),
    Impl {
        impl_: PsiNode<RsImplItem>,
        is_inherent: bool,
    },
}

impl RsAbstractableOwner {
    pub fn is_inherent_impl(&self) -> bool {
        matches!(
            self,
            RsAbstractableOwner::Impl {
                is_inherent: true,
                ..
            }
        )
    }

    pub fn is_trait_impl(&self) -> bool {
        matches!(
            self,
            RsAbstractableOwner::Impl {
                is_inherent: false,
                ..
            }
        )
    }

    pub fn is_impl_or_trait(&self) -> bool {
        matches!(
            self,
            RsAbstractableOwner::Impl { .. } | RsAbstractableOwner::Trait(_)
        )
    }
}

pub trait RsAbstractableExt: RsAbstractable {
    /// Where the item is declared, following contexts.
    fn owner(&self, db: &RoverDb) -> RsAbstractableOwner;

    /// Where the item is declared, following syntactic (stub) parents only.
    fn owner_by_syntax_only(&self, db: &RoverDb) -> RsAbstractableOwner;

    /// The item of the implemented trait that an item of a trait impl implements.
    fn super_item(&self, db: &RoverDb) -> Option<AnyRsAbstractable>;

    /// The items of the impls of the trait that implement this trait item.
    fn search_for_implementations(&self, db: &RoverDb) -> Vec<AnyRsAbstractable>;

    /// Whether a trait item can be accessed by the trait name, like `Trait::foo`: only if it
    /// has a `self` parameter or `Self` in its signature.
    fn can_be_accessed_by_trait_name(&self, db: &RoverDb) -> bool;
}

impl<T: RsAbstractable + ?Sized> RsAbstractableExt for T {
    fn owner(&self, db: &RoverDb) -> RsAbstractableOwner {
        get_owner(db, self.context(db), |it| it.context(db))
    }

    fn owner_by_syntax_only(&self, db: &RoverDb) -> RsAbstractableOwner {
        get_owner(db, self.stub_parent(db), |it| it.stub_parent(db))
    }

    fn super_item(&self, db: &RoverDb) -> Option<AnyRsAbstractable> {
        let RsAbstractableOwner::Impl { impl_, .. } = self.owner(db) else {
            return None;
        };
        let super_trait = impl_.trait_ref(db)?.resolve_to_trait(db)?;
        let element = AnyRsAbstractable::from_psi_node(self.psi())?;
        super_trait.find_corresponding_element(db, &element)
    }

    fn search_for_implementations(&self, db: &RoverDb) -> Vec<AnyRsAbstractable> {
        let Some(trait_item) = self.ancestor_strict::<PsiNode<RsTraitItem>>(db) else {
            return Vec::new();
        };
        let Some(element) = AnyRsAbstractable::from_psi_node(self.psi()) else {
            return Vec::new();
        };
        RsTraitItemExt::search_for_implementations(&trait_item, db)
            .iter()
            .filter_map(|impl_| impl_.find_corresponding_element(db, &element))
            .collect()
    }

    fn can_be_accessed_by_trait_name(&self, db: &RoverDb) -> bool {
        debug_assert!(matches!(self.owner(db), RsAbstractableOwner::Trait(_)));
        let ty = match AnyRsAbstractable::from_psi_node(self.psi()) {
            Some(AnyRsAbstractable::Function(function)) => {
                if function.self_parameter(db).is_some() {
                    return true;
                }
                Ty::from(TypeInferenceWalkerRsFunctionExt::type_(&function, db))
            }
            Some(AnyRsAbstractable::Constant(constant)) => match constant.type_reference(db) {
                Some(type_reference) => type_reference.raw_type(db),
                None => return false,
            },
            _ => return false,
        };
        ty.visit_with(&mut SelfTypeVisitor)
    }
}

struct SelfTypeVisitor;

impl TypeVisitor for SelfTypeVisitor {
    fn visit_ty(&mut self, ty: &Ty) -> bool {
        ty.is_self() || ty.super_visit_with(self)
    }
}

fn get_owner(
    db: &RoverDb,
    ancestor: Option<PsiNode<RsNode>>,
    get_ancestor: impl FnOnce(&PsiNode<RsNode>) -> Option<PsiNode<RsNode>>,
) -> RsAbstractableOwner {
    let Some(ancestor) = ancestor else {
        return RsAbstractableOwner::Free;
    };
    match ancestor.kind() {
        SyntaxKind::FOREIGN_MOD_ITEM => RsAbstractableOwner::Foreign,
        SyntaxKind::MEMBERS => {
            let trait_or_impl = get_ancestor(&ancestor);
            if let Some(impl_) = trait_or_impl.as_ref().and_then(PsiNode::cast::<RsImplItem>) {
                let is_inherent = impl_.trait_ref(db).is_none();
                RsAbstractableOwner::Impl { impl_, is_inherent }
            } else if let Some(trait_) = trait_or_impl
                .as_ref()
                .and_then(PsiNode::cast::<RsTraitItem>)
            {
                RsAbstractableOwner::Trait(trait_)
            } else {
                tracing::error!("members of neither a trait nor an impl: {trait_or_impl:?}");
                RsAbstractableOwner::Free
            }
        }
        _ => RsAbstractableOwner::Free,
    }
}

pub trait RsAbstractableRsTraitOrImplExt: RsTraitOrImpl {
    /// The member of this trait or impl with the same kind and name as `element`.
    fn find_corresponding_element(
        &self,
        db: &RoverDb,
        element: &AnyRsAbstractable,
    ) -> Option<AnyRsAbstractable>;
}

impl<T: RsTraitOrImpl + ?Sized> RsAbstractableRsTraitOrImplExt for T {
    fn find_corresponding_element(
        &self,
        db: &RoverDb,
        element: &AnyRsAbstractable,
    ) -> Option<AnyRsAbstractable> {
        self.expanded_members(db)
            .into_iter()
            .find(|member| member.kind() == element.kind() && member.name(db) == element.name(db))
    }
}
