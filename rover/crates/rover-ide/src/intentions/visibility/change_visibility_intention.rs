//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/visibility/ChangeVisibilityIntention.kt

use std::hash::{Hash, Hasher};

use rover_base::bundle::RsBundle;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::psi::element::{FromPsiNode, PsiElement, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::{
    AnyRsAbstractable, PsiElementSyntaxElementExt, RsAbstractableExt, RsAbstractableOwner,
    RsElementExt, RsNameIdentifierOwner, RsNamedElement, RsVisibility, RsVisibilityOwner,
    RsVisible,
};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::{SyntaxKind, nodes};
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{Direction, SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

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
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<Context> {
        let parent = PsiNode::new(RsNode::from(element.parent()?));
        let visible_element = parent.ancestor_or_self::<AnyRsVisibilityOwner>(db)?;
        if !is_valid_visibility_owner(db, &visible_element) {
            return None;
        }
        if !is_valid_place(db, &visible_element, element) {
            return None;
        }
        if !self.is_applicable(db, &visible_element) {
            return None;
        }

        let name = name_of(db, &visible_element)
            .map(|name| format!(" `{name}`"))
            .unwrap_or_default();
        let text = RsBundle::message("intention.name.make", &[&name, &self.visibility()]);
        Some(Context {
            element: visible_element,
            text,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: Context) {
        ChangeVisibilityIntention::invoke(self, ctx, applicable)
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }
}

pub fn is_valid_visibility_owner(db: &RoverDb, visible: &impl RsVisibilityOwner) -> bool {
    let psi = visible.psi();
    if psi.kind() == SyntaxKind::ENUM_VARIANT {
        return false;
    }
    if psi.containing_crate(db).origin() != PackageOrigin::Workspace {
        return false;
    }

    if let Some(abstractable) = AnyRsAbstractable::from_psi_node(psi) {
        let owner = abstractable.owner(db);
        if matches!(owner, RsAbstractableOwner::Trait(_)) || owner.is_trait_impl() {
            return false;
        }
    }
    true
}

pub fn make_private(ctx: &mut ActionContext<'_>, element: &impl RsVisibilityOwner) {
    let db = ctx.db;
    let Some(vis) = element.vis(db) else {
        return;
    };
    let vis = SyntaxElement::from(vis.syntax(db));
    let mut editor = SyntaxEditor::new(vis.parent().expect("a visibility has a parent"));
    if let Some(whitespace) = vis
        .next_sibling_or_token()
        .filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
    {
        editor.delete(whitespace);
    }
    editor.delete(vis);
    if let Err(error) = ctx.add_syntax_edit(editor) {
        tracing::error!("cannot make an item private: {error}");
    }
}

/// The element `pub` is inserted before: the name of the item or the first of the keywords
/// (`extern "C"`, `unsafe`, `const`, `async` etc.) in front of it.
pub fn find_insertion_anchor(
    db: &RoverDb,
    element: &impl RsVisibilityOwner,
) -> Option<SyntaxElement> {
    let mut anchor = get_anchor(db, element)?;
    // Elements between `pub` and the item keyword, like `extern "C"`, `unsafe`, `const` or
    // `async`, are skipped over so that `pub` is inserted before them. If the previous sibling is
    // an attribute or there is none, `pub` goes right before the anchor.
    while let Some(prev) = anchor.get_prev_non_comment_sibling() {
        if prev.kind() == SyntaxKind::OUTER_ATTR.raw() {
            break;
        }
        anchor = prev;
    }
    Some(anchor)
}

pub fn make_public(
    ctx: &mut ActionContext<'_>,
    element: &impl RsVisibilityOwner,
    crate_restricted: bool,
) {
    let db = ctx.db;
    let anchor = find_insertion_anchor(db, element);

    let factory = RsPsiFactory::new();
    let new_vis = if crate_restricted {
        factory.create_pub_crate_restricted()
    } else {
        factory.create_pub()
    };
    let new_vis = new_vis.syntax().clone();

    let owner = element.syntax(db);
    let mut editor = SyntaxEditor::new(owner.clone());
    match element.vis(db) {
        Some(current_vis) => editor.replace(current_vis.syntax(db), new_vis),
        None => match anchor {
            Some(anchor) => {
                let space = factory.create_whitespace(" ");
                editor.insert_all_before(anchor, vec![new_vis.into(), space.into()]);
            }
            None => editor.append_child(&owner, new_vis),
        },
    }
    if let Err(error) = ctx.add_syntax_edit(editor) {
        tracing::error!("cannot make an item public: {error}");
    }
}

fn get_anchor(db: &RoverDb, element: &impl PsiElement) -> Option<SyntaxElement> {
    match AnyRsVisibilityOwner::from_psi_node(element.psi())? {
        AnyRsVisibilityOwner::Constant(it) => it.name_identifier(db),
        AnyRsVisibilityOwner::EnumItem(it) => it.name_identifier(db),
        AnyRsVisibilityOwner::ExternCrateItem(it) => it.name_identifier(db),
        AnyRsVisibilityOwner::Function(it) => it.name_identifier(db),
        AnyRsVisibilityOwner::Macro2(it) => it.name_identifier(db),
        AnyRsVisibilityOwner::ModDeclItem(it) => it.name_identifier(db),
        AnyRsVisibilityOwner::ModItem(it) => it.name_identifier(db),
        AnyRsVisibilityOwner::StructItem(it) => it.name_identifier(db),
        AnyRsVisibilityOwner::TraitAlias(it) => it.name_identifier(db),
        AnyRsVisibilityOwner::TraitItem(it) => it.name_identifier(db),
        AnyRsVisibilityOwner::TypeAlias(it) => it.name_identifier(db),
        AnyRsVisibilityOwner::EnumVariant(it) => it.name_identifier(db),
        AnyRsVisibilityOwner::NamedFieldDecl(it) => it.name_identifier(db),
        AnyRsVisibilityOwner::TupleFieldDecl(it) => {
            return it
                .syntax_node(db)
                .type_reference()
                .map(|it| it.syntax().clone().into());
        }
        AnyRsVisibilityOwner::UseItem(it) => it.syntax_node(db).use_(),
        AnyRsVisibilityOwner::ForeignModItem(_) | AnyRsVisibilityOwner::ImplItem(_) => None,
    }
    .map(SyntaxElement::from)
}

fn name_of(db: &RoverDb, element: &AnyRsVisibilityOwner) -> Option<SmolStr> {
    match element {
        AnyRsVisibilityOwner::Constant(it) => it.name(db),
        AnyRsVisibilityOwner::EnumItem(it) => it.name(db),
        AnyRsVisibilityOwner::ExternCrateItem(it) => it.name(db),
        AnyRsVisibilityOwner::Function(it) => it.name(db),
        AnyRsVisibilityOwner::Macro2(it) => it.name(db),
        AnyRsVisibilityOwner::ModDeclItem(it) => it.name(db),
        AnyRsVisibilityOwner::ModItem(it) => it.name(db),
        AnyRsVisibilityOwner::StructItem(it) => it.name(db),
        AnyRsVisibilityOwner::TraitAlias(it) => it.name(db),
        AnyRsVisibilityOwner::TraitItem(it) => it.name(db),
        AnyRsVisibilityOwner::TypeAlias(it) => it.name(db),
        AnyRsVisibilityOwner::EnumVariant(it) => it.name(db),
        AnyRsVisibilityOwner::NamedFieldDecl(it) => it.name(db),
        AnyRsVisibilityOwner::ForeignModItem(_)
        | AnyRsVisibilityOwner::ImplItem(_)
        | AnyRsVisibilityOwner::TupleFieldDecl(_)
        | AnyRsVisibilityOwner::UseItem(_) => None,
    }
}

/// Whether `element` is in a valid place in `visible_element` for running the intention.
fn is_valid_place(
    db: &RoverDb,
    visible_element: &AnyRsVisibilityOwner,
    element: &SyntaxToken,
) -> bool {
    let anchor = match visible_element {
        AnyRsVisibilityOwner::Constant(it) => it.syntax_node(db).const_(),
        AnyRsVisibilityOwner::EnumItem(it) => it.syntax_node(db).enum_(),
        AnyRsVisibilityOwner::NamedFieldDecl(_) | AnyRsVisibilityOwner::TupleFieldDecl(_) => {
            return true;
        }
        AnyRsVisibilityOwner::Function(it) => it.syntax_node(db).fn_(),
        AnyRsVisibilityOwner::Macro2(it) => it.syntax_node(db).macro_kw(),
        AnyRsVisibilityOwner::ModDeclItem(it) => it.syntax_node(db).mod_(),
        AnyRsVisibilityOwner::ModItem(it) => it.syntax_node(db).mod_(),
        AnyRsVisibilityOwner::StructItem(it) => it.syntax_node(db).struct_(),
        AnyRsVisibilityOwner::TraitAlias(it) => it.syntax_node(db).trait_(),
        AnyRsVisibilityOwner::TraitItem(it) => it.syntax_node(db).trait_(),
        AnyRsVisibilityOwner::TypeAlias(it) => it.syntax_node(db).type_kw(),
        AnyRsVisibilityOwner::UseItem(_) => return true,
        AnyRsVisibilityOwner::EnumVariant(_)
        | AnyRsVisibilityOwner::ExternCrateItem(_)
        | AnyRsVisibilityOwner::ForeignModItem(_)
        | AnyRsVisibilityOwner::ImplItem(_) => None,
    };
    let Some(anchor) = anchor else {
        return false;
    };

    element == &anchor
        || SyntaxElement::from(anchor)
            .siblings_with_tokens(Direction::Prev)
            .skip(1)
            .any(|sibling| match sibling {
                SyntaxElement::Token(token) => &token == element,
                SyntaxElement::Node(node) => element.parent_ancestors().any(|it| it == node),
            })
}
