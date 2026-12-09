//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/visibility/ChangeVisibilityIntention.kt

use std::hash::{Hash, Hasher};

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::{RsVisibilityOwner, RsVisible, RsVisibility};
use rover_db::RoverDb;
use rover_syntax::generated::{SyntaxKind, nodes};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::action::{ActionContext, InvokeInside, RsElementBaseIntentionAction};
use crate::framework::editor::Editor;

macro_rules! visibility_owner_enum {
    ($($variant:ident($node:ty) = $kind:ident,)+) => {
        /// An IntelliJ-Rust `RsVisibilityOwner`: an element with a visibility modifier.
        #[derive(Debug, Clone)]
        pub enum AnyRsVisibilityOwner {
            $($variant(PsiNode<$node>),)+
        }

        impl PsiElement for AnyRsVisibilityOwner {
            fn psi(&self) -> PsiNode<RsNode> {
                match self {
                    $(AnyRsVisibilityOwner::$variant(node) => node.upcast(),)+
                }
            }

            fn node_key(&self) -> NodeKey {
                match self {
                    $(AnyRsVisibilityOwner::$variant(node) => node.node_key(),)+
                }
            }
        }

        impl RsElement for AnyRsVisibilityOwner {}

        impl RsVisible for AnyRsVisibilityOwner {
            fn visibility(&self, db: &RoverDb) -> RsVisibility {
                match self {
                    $(AnyRsVisibilityOwner::$variant(node) => RsVisible::visibility(node, db),)+
                }
            }

            fn is_public(&self, db: &RoverDb) -> bool {
                match self {
                    $(AnyRsVisibilityOwner::$variant(node) => RsVisible::is_public(node, db),)+
                }
            }
        }

        impl RsVisibilityOwner for AnyRsVisibilityOwner {}

        impl FromPsiNode for AnyRsVisibilityOwner {
            fn from_psi_node(node: PsiNode<RsNode>) -> Option<AnyRsVisibilityOwner> {
                Some(match SyntaxKind::from_raw(node.raw_kind())? {
                    $(SyntaxKind::$kind => AnyRsVisibilityOwner::$variant(node.cast()?),)+
                    _ => return None,
                })
            }
        }

        $(
            impl From<PsiNode<$node>> for AnyRsVisibilityOwner {
                fn from(node: PsiNode<$node>) -> AnyRsVisibilityOwner {
                    AnyRsVisibilityOwner::$variant(node)
                }
            }
        )+

        impl PartialEq for AnyRsVisibilityOwner {
            fn eq(&self, other: &AnyRsVisibilityOwner) -> bool {
                self.node_key() == other.node_key()
            }
        }

        impl Eq for AnyRsVisibilityOwner {}

        impl Hash for AnyRsVisibilityOwner {
            fn hash<H: Hasher>(&self, state: &mut H) {
                self.node_key().hash(state);
            }
        }
    };
}

visibility_owner_enum! {
    Constant(nodes::RsConstant) = CONSTANT,
    EnumItem(nodes::RsEnumItem) = ENUM_ITEM,
    ExternCrateItem(nodes::RsExternCrateItem) = EXTERN_CRATE_ITEM,
    ForeignModItem(nodes::RsForeignModItem) = FOREIGN_MOD_ITEM,
    Function(nodes::RsFunction) = FUNCTION,
    ImplItem(nodes::RsImplItem) = IMPL_ITEM,
    Macro2(nodes::RsMacro2) = MACRO_2,
    ModDeclItem(nodes::RsModDeclItem) = MOD_DECL_ITEM,
    ModItem(nodes::RsModItem) = MOD_ITEM,
    StructItem(nodes::RsStructItem) = STRUCT_ITEM,
    TraitAlias(nodes::RsTraitAlias) = TRAIT_ALIAS,
    TraitItem(nodes::RsTraitItem) = TRAIT_ITEM,
    TypeAlias(nodes::RsTypeAlias) = TYPE_ALIAS,
    UseItem(nodes::RsUseItem) = USE_ITEM,
    EnumVariant(nodes::RsEnumVariant) = ENUM_VARIANT,
    NamedFieldDecl(nodes::RsNamedFieldDecl) = NAMED_FIELD_DECL,
    TupleFieldDecl(nodes::RsTupleFieldDecl) = TUPLE_FIELD_DECL,
}

/// The context of a visibility intention: the element whose visibility is changed and the text
/// the intention is shown with for it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Context {
    pub element: AnyRsVisibilityOwner,
    pub text: String,
}

/// An intention changing the visibility of an item, IntelliJ-Rust's `ChangeVisibilityIntention`.
///
/// Every implementation is an [`RsElementBaseIntentionAction`] with [`Context`] as its context.
pub trait ChangeVisibilityIntention: Send + Sync {
    /// The visibility the intention changes the item to, as shown in its text.
    fn visibility(&self) -> &'static str;

    fn is_applicable(&self, db: &RoverDb, element: &AnyRsVisibilityOwner) -> bool;

    /// Makes a public item private and a private one `pub(crate)`.
    fn invoke(&self, ctx: &mut ActionContext<'_>, context: Context) {
        let db = ctx.db;
        if context.element.is_public(db) {
            make_private(ctx, &context.element);
        } else {
            make_public(ctx, &context.element, true);
        }
    }
}

impl<T: ChangeVisibilityIntention> RsElementBaseIntentionAction for T {
    type Ctx = Context;

    fn text(&self) -> String {
        String::new()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.change.item.visibility", &[])
    }

    fn text_for(&self, ctx: &Context) -> String {
        ctx.text.clone()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<Context> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: Context) {
        ChangeVisibilityIntention::invoke(self, ctx, applicable)
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }
}

pub fn is_valid_visibility_owner(db: &RoverDb, visible: &impl RsVisibilityOwner) -> bool {
    todo!()
}

pub fn make_private(ctx: &mut ActionContext<'_>, element: &impl RsVisibilityOwner) {
    todo!()
}

/// The element `pub` is inserted before: the name of the item or the first of the keywords
/// (`extern "C"`, `unsafe`, `const`, `async` etc.) in front of it.
pub fn find_insertion_anchor(
    db: &RoverDb,
    element: &impl RsVisibilityOwner,
) -> Option<SyntaxElement> {
    todo!()
}

pub fn make_public(
    ctx: &mut ActionContext<'_>,
    element: &impl RsVisibilityOwner,
    crate_restricted: bool,
) {
    todo!()
}

fn get_anchor(db: &RoverDb, element: &impl PsiElement) -> Option<SyntaxElement> {
    todo!()
}

/// Whether `element` is in a valid place in `visible_element` for running the intention.
fn is_valid_place(
    db: &RoverDb,
    visible_element: &AnyRsVisibilityOwner,
    element: &SyntaxToken,
) -> bool {
    todo!()
}
