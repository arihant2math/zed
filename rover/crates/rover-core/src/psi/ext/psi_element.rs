//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/PsiElement.kt

use std::fmt;
use std::iter;
use std::ops::Deref;

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_cargo::cargo::ProjectLayout;
use rover_cargo::project::workspace::{Edition, PackageOrigin};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsAlias, RsArrayType, RsBinaryOp, RsBlockExpr, RsConstParameter, RsConstant, RsEnumItem,
    RsEnumVariant, RsExprStmt, RsExternCrateItem, RsFnPointerType, RsForeignModItem, RsFunction,
    RsImplItem, RsInnerAttr, RsLetDecl, RsLifetime, RsLifetimeParameter, RsLitExpr, RsMacro,
    RsMacro2, RsMacroCall, RsMetaItem, RsMetaItemArgs, RsModDeclItem, RsModItem, RsNamedFieldDecl,
    RsPath, RsPathType, RsPolybound, RsRefLikeType, RsSelfParameter, RsStructItem, RsTraitAlias,
    RsTraitItem, RsTraitType, RsTypeAlias, RsTypeParameter, RsUnaryExpr, RsUseItem, RsUseSpeck,
    RsValueParameter, RsVis,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_COMMENTS, RS_KEYWORDS};

use crate::psi::element::{FILE_KINDS, RsFileNode};
use crate::psi::ext::rs_element::RsElementPsiElementExt;
use crate::psi::openapiext::psi::find_descendants_with_macros_of_any_type;
pub use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode, StubRef};
use crate::psi::rs_file::{RsFile, RsFileBase};
use crate::stubs::stub_implementations::*;

/// Node types whose stubs carry data: the stub payload type of the node type.
pub trait RsStubbedNode: AstNode {
    type Stub: 'static;

    fn stub_of(payload: &RsStubPayload) -> Option<&Self::Stub>;
}

macro_rules! stubbed_nodes {
    ($($node:ty => $variant:ident($stub:ty),)+) => {
        $(
            impl RsStubbedNode for $node {
                type Stub = $stub;

                fn stub_of(payload: &RsStubPayload) -> Option<&$stub> {
                    match payload {
                        RsStubPayload::$variant(stub) => Some(stub),
                        _ => None,
                    }
                }
            }
        )+
    };
}

stubbed_nodes! {
    RsFileNode => File(RsFileStub),
    RsExternCrateItem => ExternCrateItem(RsExternCrateItemStub),
    RsUseItem => UseItem(RsUseItemStub),
    RsUseSpeck => UseSpeck(RsUseSpeckStub),
    RsStructItem => StructItem(RsStructItemStub),
    RsEnumItem => EnumItem(RsEnumItemStub),
    RsEnumVariant => EnumVariant(RsEnumVariantStub),
    RsModDeclItem => ModDeclItem(RsModDeclItemStub),
    RsModItem => ModItem(RsModItemStub),
    RsTraitItem => TraitItem(RsTraitItemStub),
    RsImplItem => ImplItem(RsImplItemStub),
    RsTraitAlias => TraitAlias(RsTraitAliasStub),
    RsFunction => Function(RsFunctionStub),
    RsConstant => Constant(RsConstantStub),
    RsTypeAlias => TypeAlias(RsTypeAliasStub),
    RsForeignModItem => ForeignMod(RsForeignModStub),
    RsNamedFieldDecl => NamedFieldDecl(RsNamedFieldDeclStub),
    RsAlias => Alias(RsAliasStub),
    RsPath => Path(RsPathStub),
    RsTypeParameter => TypeParameter(RsTypeParameterStub),
    RsConstParameter => ConstParameter(RsConstParameterStub),
    RsValueParameter => ValueParameter(RsValueParameterStub),
    RsSelfParameter => SelfParameter(RsSelfParameterStub),
    RsRefLikeType => RefLikeType(RsRefLikeTypeStub),
    RsFnPointerType => FnPointerType(RsFnPointerTypeStub),
    RsTraitType => TraitType(RsTraitTypeStub),
    RsPathType => PathType(RsPathTypeStub),
    RsArrayType => ArrayType(RsArrayTypeStub),
    RsLifetime => Lifetime(RsLifetimeStub),
    RsLifetimeParameter => LifetimeParameter(RsLifetimeParameterStub),
    RsInnerAttr => InnerAttr(RsInnerAttrStub),
    RsMetaItem => MetaItem(RsMetaItemStub),
    RsMetaItemArgs => MetaItemArgs(RsMetaItemArgsStub),
    RsBinaryOp => BinaryOp(RsBinaryOpStub),
    RsExprStmt => ExprStmt(RsExprStmtStub),
    RsLetDecl => LetDecl(RsLetDeclStub),
    RsBlockExpr => BlockExpr(RsBlockExprStub),
    RsLitExpr => LitExpr(RsLitExprStub),
    RsUnaryExpr => UnaryExpr(RsUnaryExprStub),
    RsPolybound => Polybound(RsPolyboundStub),
    RsVis => Vis(RsVisStub),
}

macro_rules! boxed_stubbed_nodes {
    ($($node:ty => $variant:ident($stub:ty),)+) => {
        $(
            impl RsStubbedNode for $node {
                type Stub = $stub;

                fn stub_of(payload: &RsStubPayload) -> Option<&$stub> {
                    match payload {
                        RsStubPayload::$variant(stub) => Some(&**stub),
                        _ => None,
                    }
                }
            }
        )+
    };
}

boxed_stubbed_nodes! {
    RsMacro => Macro(RsMacroStub),
    RsMacro2 => Macro2(RsMacro2Stub),
    RsMacroCall => MacroCall(RsMacroCallStub),
}

/// The typed stub of a node, IntelliJ's `greenStub`. Dereferences to the stub payload.
#[derive(Clone)]
pub struct GreenStub<S: 'static> {
    stub: StubRef,
    payload: fn(&RsStubPayload) -> Option<&S>,
}

impl<S: 'static> GreenStub<S> {
    pub fn stub_ref(&self) -> &StubRef {
        &self.stub
    }
}

impl<S: 'static> Deref for GreenStub<S> {
    type Target = S;

    fn deref(&self) -> &S {
        self.stub
            .payload::<RsStubPayload>()
            .and_then(self.payload)
            .expect("invariant: a green stub has the payload of its node type")
    }
}

impl<S: fmt::Debug + 'static> fmt::Debug for GreenStub<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

pub trait PsiElementPsiNodeExt {
    type Stub: 'static;

    /// The stub of the node with its typed payload, IntelliJ's `greenStub`.
    fn green_stub(&self, db: &RoverDb) -> Option<GreenStub<Self::Stub>>;
}

impl<N: RsStubbedNode> PsiElementPsiNodeExt for PsiNode<N> {
    type Stub = N::Stub;

    fn green_stub(&self, db: &RoverDb) -> Option<GreenStub<N::Stub>> {
        let stub = self.stub(db)?;
        N::stub_of(stub.payload::<RsStubPayload>()?)?;
        Some(GreenStub {
            stub,
            payload: N::stub_of,
        })
    }
}

pub trait PsiElementExt: PsiElement {
    /// The element and its ancestors following stub parents where possible, up to the file.
    fn stub_ancestors<'db>(&self, db: &'db RoverDb) -> impl Iterator<Item = PsiNode<RsNode>> + 'db {
        iter::successors(Some(self.psi()), move |node| {
            if node.kind() == SyntaxKind::FILE {
                None
            } else {
                node.stub_parent(db)
            }
        })
    }

    /// Pairs of `(element, parent)` from the element up to the child of the file.
    fn ancestor_pairs<'db>(
        &self,
        db: &'db RoverDb,
    ) -> impl Iterator<Item = (PsiNode<RsNode>, PsiNode<RsNode>)> + 'db;

    /// The parent stub's element when the element is stub-backed, the parent otherwise.
    fn stub_parent(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        self.parent(db)
    }

    /// The leaves before the element in the tree, nearest first.
    fn left_leaves(&self, db: &RoverDb) -> impl Iterator<Item = SyntaxToken> + use<Self> {
        let first = self.syntax(db).first_token();
        iter::successors(
            first.and_then(|it| it.prev_token()),
            SyntaxToken::prev_token,
        )
    }

    fn right_siblings(&self, db: &RoverDb) -> impl Iterator<Item = SyntaxElement> + use<Self> {
        let next = self.syntax(db).next_sibling_or_token();
        iter::successors(next, SyntaxElement::next_sibling_or_token)
    }

    fn left_siblings(&self, db: &RoverDb) -> impl Iterator<Item = SyntaxElement> + use<Self> {
        let prev = self.syntax(db).prev_sibling_or_token();
        iter::successors(prev, SyntaxElement::prev_sibling_or_token)
    }

    fn children_with_leaves(
        &self,
        db: &RoverDb,
    ) -> impl Iterator<Item = SyntaxElement> + use<Self> {
        self.syntax(db).children_with_tokens()
    }

    /// The element type of the node, IntelliJ's `elementType`.
    fn element_type(&self) -> SyntaxKind {
        self.kind()
    }

    /// The nearest strict ancestor of type `T`, not looking above the first ancestor whose kind
    /// is in `stop_at`.
    fn ancestor_strict_with_stop_at<T: FromPsiNode>(
        &self,
        db: &RoverDb,
        stop_at: TokenSet,
    ) -> Option<T>;

    fn ancestor_or_self_with_stop_at<T: FromPsiNode>(
        &self,
        db: &RoverDb,
        stop_at: TokenSet,
    ) -> Option<T>;

    /// The nearest strict ancestor of type `T` following stub parents,
    /// IntelliJ's `getStubOrPsiParentOfType`.
    fn stub_ancestor_strict<T: FromPsiNode>(&self, db: &RoverDb) -> Option<T> {
        self.stub_ancestors(db).skip(1).find_map(T::from_psi_node)
    }

    /// The descendants of type `T`, the element itself included.
    fn descendants_of_type_or_self<T: FromPsiNode>(&self, db: &RoverDb) -> Vec<T>;

    fn descendant_of_type<T: FromPsiNode>(
        &self,
        db: &RoverDb,
        predicate: impl FnMut(&T) -> bool,
    ) -> Option<T> {
        self.descendants_of_type::<T>(db)
            .into_iter()
            .find(predicate)
    }

    fn stub_descendants_of_type_strict<T: FromPsiNode>(&self, db: &RoverDb) -> Vec<T> {
        self.stub_descendants_of_type(db, true)
    }

    fn stub_descendants_of_type_or_self<T: FromPsiNode>(&self, db: &RoverDb) -> Vec<T> {
        self.stub_descendants_of_type(db, false)
    }

    fn stub_descendant_of_type_or_strict<T: FromPsiNode>(&self, db: &RoverDb) -> Option<T>;

    fn stub_descendant_of_type_or_self<T: FromPsiNode>(&self, db: &RoverDb) -> Option<T>;

    /// The strict descendants of type `T`, including those in the expansions of macro calls.
    fn descendants_with_macros_of_type<T: FromPsiNode>(&self, db: &RoverDb) -> Vec<T>;

    /// The first child of `kind`, taken from the stub tree when the element has a stub.
    fn stub_child_of_element_type(&self, db: &RoverDb, kind: SyntaxKind)
    -> Option<PsiNode<RsNode>>;

    /// The file of the element, the file of the context of a code fragment for elements of code
    /// fragments.
    fn contextual_file(&self, db: &RoverDb) -> Option<RsFileBase>;

    /// The Rust file of the element, unwrapping code fragments to the files of their contexts.
    fn containing_rs_file_skipping_code_fragments(&self, db: &RoverDb) -> Option<RsFile>;

    fn is_context_of(&self, db: &RoverDb, child: &impl PsiElement) -> bool {
        let key = self.node_key();
        child.contexts(db).any(|it| it.node_key() == key)
    }

    fn start_offset(&self) -> TextSize {
        self.text_range().start()
    }

    fn end_offset(&self) -> TextSize {
        self.text_range().end()
    }

    fn end_offset_in_parent(&self, db: &RoverDb) -> TextSize;

    /// The range of the element extended by `prev` if `prev` is whitespace.
    fn range_with_prev_space_with_prev(&self, prev: Option<&SyntaxElement>) -> TextRange;

    /// The range of the element extended by the preceding whitespace leaf.
    fn range_with_prev_space(&self, db: &RoverDb) -> TextRange;

    /// Whether the element belongs to the copy of a file an intention preview works on.
    fn is_intention_preview_element(&self, db: &RoverDb) -> bool;

    /// The same element in the intention preview copy of its file, if the preview is active.
    fn find_preview_copy_if_needed(&self, db: &RoverDb) -> Self
    where
        Self: Sized + Clone;
}

impl<T: PsiElement + ?Sized> PsiElementExt for T {
    fn ancestor_pairs<'db>(
        &self,
        db: &'db RoverDb,
    ) -> impl Iterator<Item = (PsiNode<RsNode>, PsiNode<RsNode>)> + 'db {
        let start = self.parent(db).map(|parent| (self.psi(), parent));
        iter::successors(start, move |(_, parent)| {
            if parent.kind() == SyntaxKind::FILE {
                return None;
            }
            let grand_parent = parent.parent(db)?;
            Some((parent.clone(), grand_parent))
        })
    }

    fn ancestor_strict_with_stop_at<A: FromPsiNode>(
        &self,
        db: &RoverDb,
        stop_at: TokenSet,
    ) -> Option<A> {
        let start = self.psi();
        if FILE_KINDS.contains(start.raw_kind()) {
            return None;
        }
        parent_of_type_with_stop_at(db, start.parent(db), stop_at)
    }

    fn ancestor_or_self_with_stop_at<A: FromPsiNode>(
        &self,
        db: &RoverDb,
        stop_at: TokenSet,
    ) -> Option<A> {
        parent_of_type_with_stop_at(db, Some(self.psi()), stop_at)
    }

    fn descendants_of_type_or_self<D: FromPsiNode>(&self, db: &RoverDb) -> Vec<D> {
        self.syntax(db)
            .descendants()
            .filter_map(|node| D::from_psi_node(PsiNode::new(RsNode::from(node))))
            .collect()
    }

    fn stub_descendant_of_type_or_strict<D: FromPsiNode>(&self, db: &RoverDb) -> Option<D> {
        get_stub_descendant_of_type(db, Some(&self.psi()), true)
    }

    fn stub_descendant_of_type_or_self<D: FromPsiNode>(&self, db: &RoverDb) -> Option<D> {
        get_stub_descendant_of_type(db, Some(&self.psi()), false)
    }

    fn descendants_with_macros_of_type<D: FromPsiNode>(&self, db: &RoverDb) -> Vec<D> {
        find_descendants_with_macros_of_any_type(db, Some(&self.psi()), true)
    }

    fn stub_child_of_element_type(
        &self,
        db: &RoverDb,
        kind: SyntaxKind,
    ) -> Option<PsiNode<RsNode>> {
        let psi = self.psi();
        if psi.is_stub_based()
            && let Some(stub) = psi.stub(db)
        {
            return stub
                .children()
                .find(|child| child.raw_kind() == kind.raw())
                .and_then(|child| child.psi());
        }
        self.syntax(db)
            .children()
            .find(|child| child.kind() == kind.raw())
            .map(|child| PsiNode::new(RsNode::from(child)))
    }

    fn contextual_file(&self, db: &RoverDb) -> Option<RsFileBase> {
        let file = self.context_or_self::<RsFileBase>(db)?;
        match file.as_code_fragment() {
            Some(_) => file.context(db)?.contextual_file(db),
            None => Some(file),
        }
    }

    fn containing_rs_file_skipping_code_fragments(&self, db: &RoverDb) -> Option<RsFile> {
        self.containing_file(db)?
            .rs_file_skipping_code_fragments(db)
    }

    fn end_offset_in_parent(&self, db: &RoverDb) -> TextSize {
        let range = self.text_range();
        let start_in_parent = match self.parent(db) {
            Some(parent) => range.start() - parent.text_range().start(),
            None => TextSize::from(0),
        };
        start_in_parent + range.len()
    }

    fn range_with_prev_space_with_prev(&self, prev: Option<&SyntaxElement>) -> TextRange {
        match prev {
            Some(prev) if prev.kind() == SyntaxKind::WHITE_SPACE.raw() => {
                self.text_range().cover(prev.text_range())
            }
            _ => self.text_range(),
        }
    }

    fn range_with_prev_space(&self, db: &RoverDb) -> TextRange {
        let prev = self.left_leaves(db).next().map(SyntaxElement::from);
        self.range_with_prev_space_with_prev(prev.as_ref())
    }

    fn is_intention_preview_element(&self, _db: &RoverDb) -> bool {
        false
    }

    fn find_preview_copy_if_needed(&self, _db: &RoverDb) -> T
    where
        T: Sized + Clone,
    {
        self.clone()
    }
}

/// The descendants of type `T` of `element` (`element` itself included unless `strict`), taken
/// from the stub tree when the element has stubs.
pub fn get_stub_descendants_of_type<T: FromPsiNode>(
    db: &RoverDb,
    element: Option<&impl PsiElement>,
    strict: bool,
) -> Vec<T> {
    match element {
        Some(element) => element.stub_descendants_of_type(db, strict),
        None => Vec::new(),
    }
}

/// The first descendant of type `T` of `element` in preorder (`element` itself included unless
/// `strict`), taken from the stub tree when the element has stubs.
pub fn get_stub_descendant_of_type<T: FromPsiNode>(
    db: &RoverDb,
    element: Option<&impl PsiElement>,
    strict: bool,
) -> Option<T> {
    let element = element?;
    let Some(stub) = element.psi().stub(db) else {
        return if strict {
            element.descendant_of_type_strict(db)
        } else {
            element.descendant_of_type_or_self(db)
        };
    };
    if strict {
        first_stub_descendant(stub.children())
    } else {
        first_stub_descendant([stub])
    }
}

fn first_stub_descendant<T: FromPsiNode>(stubs: impl IntoIterator<Item = StubRef>) -> Option<T> {
    stubs.into_iter().find_map(|stub| {
        stub.psi()
            .and_then(T::from_psi_node)
            .or_else(|| first_stub_descendant(stub.children()))
    })
}

fn parent_of_type_with_stop_at<T: FromPsiNode>(
    db: &RoverDb,
    start: Option<PsiNode<RsNode>>,
    stop_at: TokenSet,
) -> Option<T> {
    let mut element = start;
    while let Some(node) = element {
        if let Some(found) = T::from_psi_node(node.clone()) {
            return Some(found);
        }
        if stop_at.contains(node.raw_kind()) || FILE_KINDS.contains(node.raw_kind()) {
            return None;
        }
        element = node.parent(db);
    }
    None
}

/// Extensions of syntax elements that may be leaves (tokens) as well as nodes.
pub trait PsiElementSyntaxElementExt {
    /// The first previous sibling that is neither whitespace nor a comment.
    fn get_prev_non_comment_sibling(&self) -> Option<SyntaxElement>;

    /// The first next sibling that is neither whitespace nor a comment.
    fn get_next_non_comment_sibling(&self) -> Option<SyntaxElement>;

    /// The first previous sibling that is not whitespace.
    fn get_prev_non_whitespace_sibling(&self) -> Option<SyntaxElement>;

    /// The first next sibling that is not whitespace.
    fn get_next_non_whitespace_sibling(&self) -> Option<SyntaxElement>;

    /// Whether the element is a keyword or something that looks like one, like `await` after a
    /// dot since edition 2018.
    fn is_keyword_like(&self, db: &RoverDb) -> bool;
}

impl PsiElementSyntaxElementExt for SyntaxElement {
    fn get_prev_non_comment_sibling(&self) -> Option<SyntaxElement> {
        iter::successors(
            self.prev_sibling_or_token(),
            SyntaxElement::prev_sibling_or_token,
        )
        .find(|it| !is_whitespace_or_comment(it))
    }

    fn get_next_non_comment_sibling(&self) -> Option<SyntaxElement> {
        iter::successors(
            self.next_sibling_or_token(),
            SyntaxElement::next_sibling_or_token,
        )
        .find(|it| !is_whitespace_or_comment(it))
    }

    fn get_prev_non_whitespace_sibling(&self) -> Option<SyntaxElement> {
        iter::successors(
            self.prev_sibling_or_token(),
            SyntaxElement::prev_sibling_or_token,
        )
        .find(|it| it.kind() != SyntaxKind::WHITE_SPACE.raw())
    }

    fn get_next_non_whitespace_sibling(&self) -> Option<SyntaxElement> {
        iter::successors(
            self.next_sibling_or_token(),
            SyntaxElement::next_sibling_or_token,
        )
        .find(|it| it.kind() != SyntaxKind::WHITE_SPACE.raw())
    }

    fn is_keyword_like(&self, db: &RoverDb) -> bool {
        let kind = self.kind();
        if RS_KEYWORDS.contains(kind) || kind == SyntaxKind::BOOL_LITERAL.raw() {
            return true;
        }
        if kind != SyntaxKind::IDENTIFIER.raw() {
            return false;
        }
        let parent = match self {
            SyntaxElement::Node(node) => node.parent(),
            SyntaxElement::Token(token) => token.parent(),
        };
        let Some(parent) = parent.filter(|it| it.kind() == SyntaxKind::FIELD_LOOKUP.raw()) else {
            return false;
        };
        let parent = PsiNode::new(RsNode::from(parent));
        parent.edition(db).unwrap_or_default() != Edition::Edition2015 && self.text() == "await"
    }
}

fn is_whitespace_or_comment(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::WHITE_SPACE.raw() || RS_COMMENTS.contains(element.kind())
}

pub trait PsiElementSyntaxTokenExt {
    /// Whether a whitespace token spans more than one line.
    fn is_multi_line(&self) -> bool;
}

impl PsiElementSyntaxTokenExt for SyntaxToken {
    fn is_multi_line(&self) -> bool {
        self.text().matches('\n').count() > 1
    }
}

pub trait PsiElementFileIdExt {
    /// The source root of the file, IntelliJ's `PsiFileSystemItem.sourceRoot`.
    fn source_root(&self, db: &RoverDb) -> Option<VfsPath>;
}

impl PsiElementFileIdExt for FileId {
    fn source_root(&self, db: &RoverDb) -> Option<VfsPath> {
        let path = db.file_path(*self)?;
        let package = db.cargo_projects()?.find_package_for_file(&path)?;
        if package.origin() != PackageOrigin::Workspace {
            return None;
        }
        let content_root = package.content_root();
        ProjectLayout::SOURCES
            .iter()
            .chain(ProjectLayout::TESTS)
            .map(|dir| content_root.join(dir))
            .find(|root| path.starts_with(root) && db.vfs().find_file(root).is_some())
    }
}
