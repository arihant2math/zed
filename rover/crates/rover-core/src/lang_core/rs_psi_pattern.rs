//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/RsPsiPattern.kt

use std::fmt;
use std::sync::Arc;

use rover_base::user_data::Key;
use rover_db::RoverDb;
use rover_syntax::ast_ext::AstExt;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsCompactTT, RsConstant, RsEnumItem, RsEnumVariant, RsExternCrateItem, RsForExpr,
    RsForeignModItem, RsFunction, RsImplItem, RsIncludeMacroArgument, RsInnerAttr, RsLambdaExpr,
    RsLifetime, RsLitExpr, RsLoopExpr, RsMacro, RsMembers, RsMetaItem, RsMetaItemArgs,
    RsModDeclItem, RsModItem, RsNamedFieldDecl, RsOuterAttr, RsPath, RsStructItem, RsTraitItem,
    RsTupleFieldDecl, RsTupleFields, RsUseSpeck, RsWhileExpr,
};
use rover_syntax::literal::unescape_identifier;
use rover_syntax::parser::RsFile;
use rover_syntax::pattern::{
    ProcessingContext, PsiPattern, or, psi_element, psi_element_of, psi_element_of_kind,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::RS_COMMENTS;

use crate::psi::builtin_attributes::{RS_BUILTIN_ATTRIBUTES, RS_BUILTIN_TOOL_ATTRIBUTES};
use crate::psi::ext::{
    AnyRsAttrProcMacroOwner, AnyRsDocAndAttributeOwner, PsiElementSyntaxElementExt, RsElementExt,
    RsMod,
};
use crate::psi::rs_file::RsFileBase;
use crate::resolve::known_items::KNOWN_DERIVABLE_TRAITS;

const STATEMENT_BOUNDARIES: TokenSet = TokenSet::new(&[
    SyntaxKind::SEMICOLON.raw(),
    SyntaxKind::LBRACE.raw(),
    SyntaxKind::RBRACE.raw(),
]);

const LINT_ATTRIBUTES: &[&str] = &["allow", "expect", "warn", "deny", "forbid"];

type DbCondition = dyn Fn(&RoverDb, &SyntaxElement, &ProcessingContext) -> bool + Send + Sync;

/// A [`PsiPattern`] with an additional condition that queries the database, for patterns whose
/// conditions depend on the project model (crate roots, crate kinds).
#[derive(Clone)]
pub struct DbPsiPattern {
    name: Arc<str>,
    pattern: PsiPattern,
    condition: Arc<DbCondition>,
}

impl DbPsiPattern {
    pub fn new(
        pattern: PsiPattern,
        name: &str,
        condition: impl Fn(&RoverDb, &SyntaxElement, &ProcessingContext) -> bool + Send + Sync + 'static,
    ) -> DbPsiPattern {
        DbPsiPattern {
            name: format!("{}.{name}", pattern.name()).into(),
            pattern,
            condition: Arc::new(condition),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The syntactic part of the pattern.
    pub fn pattern(&self) -> &PsiPattern {
        &self.pattern
    }

    pub fn accepts(&self, db: &RoverDb, element: &SyntaxElement) -> bool {
        self.accepts_in(db, element, &ProcessingContext::new())
    }

    pub fn accepts_in(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        context: &ProcessingContext,
    ) -> bool {
        self.pattern.accepts_in(element, context) && (self.condition)(db, element, context)
    }

    /// Matches elements matched by this pattern or by `other`.
    pub fn or(self, other: DbPsiPattern) -> DbPsiPattern {
        DbPsiPattern::any([self, other])
    }

    /// Matches elements matched by any of `patterns`.
    pub fn any(patterns: impl IntoIterator<Item = DbPsiPattern>) -> DbPsiPattern {
        let patterns: Vec<DbPsiPattern> = patterns.into_iter().collect();
        let syntactic = or(patterns.iter().map(|pattern| pattern.pattern.clone()));
        DbPsiPattern::new(syntactic, "or", move |db, element, context| {
            patterns
                .iter()
                .any(|pattern| pattern.accepts_in(db, element, context))
        })
    }
}

impl From<PsiPattern> for DbPsiPattern {
    fn from(pattern: PsiPattern) -> DbPsiPattern {
        DbPsiPattern {
            name: pattern.name().into(),
            pattern,
            condition: Arc::new(|_, _, _| true),
        }
    }
}

impl fmt::Debug for DbPsiPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DbPsiPattern({})", self.name)
    }
}

/// Rust PSI tree patterns.
pub struct RsPsiPattern;

impl RsPsiPattern {
    /// The attribute owning the root meta item matched by [`RsPsiPattern::root_meta_item`]: an
    /// `OUTER_ATTR` or `INNER_ATTR` node.
    pub const META_ITEM_ATTR: Key<SyntaxNode> = Key::new("META_ITEM_ATTR");

    /// See `RsMetaItemExt::is_root_meta_item`.
    pub fn root_meta_item() -> PsiPattern {
        RsPsiPattern::root_meta_item_with_key(None, None)
    }

    pub fn on_statement_beginning() -> PsiPattern {
        RsPsiPattern::on_statement_beginning_with_start_words(&[])
    }

    pub fn on_statement_beginning_with_start_words(start_words: &[&str]) -> PsiPattern {
        let condition = OnStatementBeginning::new(start_words);
        psi_element().with(OnStatementBeginning::NAME, move |element| {
            condition.accepts(element)
        })
    }

    pub fn on_struct() -> PsiPattern {
        RsPsiPattern::on_item::<RsStructItem>()
    }

    pub fn on_enum() -> PsiPattern {
        RsPsiPattern::on_item::<RsEnumItem>()
    }

    pub fn on_enum_variant() -> PsiPattern {
        RsPsiPattern::on_item::<RsEnumVariant>()
    }

    pub fn on_fn() -> PsiPattern {
        RsPsiPattern::on_item::<RsFunction>()
    }

    pub fn on_mod() -> PsiPattern {
        RsPsiPattern::on_item::<RsModItem>().or(RsPsiPattern::on_item::<RsModDeclItem>())
    }

    pub fn on_static() -> PsiPattern {
        RsPsiPattern::on_item_with_pattern(
            psi_element_of::<RsConstant>().with("onStaticCondition", |element| {
                constant_kind(element) == ConstantKind::Static
            }),
        )
    }

    pub fn on_static_mut() -> PsiPattern {
        RsPsiPattern::on_item_with_pattern(
            psi_element_of::<RsConstant>().with("onStaticMutCondition", |element| {
                constant_kind(element) == ConstantKind::MutStatic
            }),
        )
    }

    pub fn on_macro() -> PsiPattern {
        RsPsiPattern::on_item::<RsMacro>()
    }

    pub fn on_tuple_struct() -> PsiPattern {
        RsPsiPattern::on_item_with_pattern(
            psi_element_of::<RsStructItem>().with_child(psi_element_of::<RsTupleFields>()),
        )
    }

    /// Attributes of a crate root file.
    pub fn on_crate() -> DbPsiPattern {
        DbPsiPattern::new(
            RsPsiPattern::on_item::<RsFile>(),
            "onCrateCondition",
            |db, element, _| {
                let Some(file) = RsFileBase::from_root(&root_of(element)) else {
                    return false;
                };
                let original = file.original_file(db);
                original
                    .as_file()
                    .is_some_and(|file| RsMod::is_crate_root(file.psi_node(), db))
            },
        )
    }

    pub fn on_extern_block() -> PsiPattern {
        RsPsiPattern::on_item::<RsForeignModItem>()
    }

    pub fn on_extern_block_decl() -> PsiPattern {
        RsPsiPattern::on_item::<RsFunction>()
            .or(RsPsiPattern::on_item::<RsConstant>())
            .or(RsPsiPattern::on_item::<RsForeignModItem>())
    }

    pub fn on_any_item() -> PsiPattern {
        RsPsiPattern::on_item_with_pattern(psi_element())
    }

    pub fn on_extern_crate() -> PsiPattern {
        RsPsiPattern::on_item::<RsExternCrateItem>()
    }

    pub fn on_trait() -> PsiPattern {
        RsPsiPattern::on_item::<RsTraitItem>()
    }

    pub fn on_test_fn() -> PsiPattern {
        RsPsiPattern::on_item_with_pattern(
            psi_element_of::<RsFunction>()
                .with_child(psi_element_of::<RsOuterAttr>().with_text("#[test]")),
        )
    }

    /// Attributes of functions in a proc-macro crate.
    pub fn on_proc_macro_fn() -> DbPsiPattern {
        DbPsiPattern::new(
            RsPsiPattern::on_fn(),
            "proc_macro crate",
            |db, element, _| {
                let Some(file) = RsFileBase::from_root(&root_of(element)) else {
                    return false;
                };
                file.as_file()
                    .is_some_and(|file| file.containing_crate(db).kind().is_proc_macro())
            },
        )
    }

    pub fn on_struct_like() -> PsiPattern {
        RsPsiPattern::on_struct()
            .or(RsPsiPattern::on_enum())
            .or(RsPsiPattern::on_enum_variant())
    }

    pub fn in_any_loop() -> PsiPattern {
        let loop_body = psi_element_of::<RsBlock>().with_parent(or([
            psi_element_of::<RsForExpr>(),
            psi_element_of::<RsLoopExpr>(),
            psi_element_of::<RsWhileExpr>(),
        ]));
        let stop_at = psi_element_of::<RsLambdaExpr>();
        psi_element().with_context("inside", move |element, context| {
            for ancestor in element.ancestors().skip(1) {
                if stop_at.accepts_in(&ancestor, context) {
                    return false;
                }
                if loop_body.accepts_in(&ancestor, context) {
                    return true;
                }
            }
            false
        })
    }

    pub fn derived_trait_meta_item() -> PsiPattern {
        psi_element_of::<RsMetaItem>().with_super_parent(
            2,
            RsPsiPattern::root_meta_item_with_key(
                Some("derive"),
                Some(psi_element_of::<RsStructItem>().or(psi_element_of::<RsEnumItem>())),
            ),
        )
    }

    /// Supposed to capture outer attributes names, like `attribute` in
    /// `#[attribute(par1, par2)]`.
    pub fn non_std_outer_attribute_meta_item() -> PsiPattern {
        let derived_trait = RsPsiPattern::derived_trait_meta_item();
        psi_element_of::<RsMetaItem>().with("nonBuiltinAttributeCondition", move |element| {
            element
                .as_node()
                .is_some_and(|meta| can_be_proc_macro_call(&derived_trait, meta))
        })
    }

    pub fn lint_attribute_meta_item() -> PsiPattern {
        RsPsiPattern::root_meta_item().with("lintAttributeCondition", |element| {
            element
                .as_node()
                .and_then(meta_item_name)
                .is_some_and(|name| LINT_ATTRIBUTES.contains(&name.as_str()))
        })
    }

    pub fn literal() -> PsiPattern {
        psi_element_of::<RsLitExpr>()
    }

    pub fn include_macro_literal() -> PsiPattern {
        RsPsiPattern::literal().with_parent(psi_element_of::<RsIncludeMacroArgument>())
    }

    pub fn path_attr_literal() -> PsiPattern {
        RsPsiPattern::literal().with_parent(RsPsiPattern::root_meta_item_with_key(
            Some("path"),
            Some(psi_element_of::<RsModDeclItem>().or(psi_element_of::<RsModItem>())),
        ))
    }

    pub fn whitespace() -> PsiPattern {
        psi_element_of_kind(SyntaxKind::WHITE_SPACE.raw())
    }

    pub fn error() -> PsiPattern {
        psi_element_of_kind(SyntaxKind::ERROR.raw())
    }

    pub fn simple_path_pattern() -> PsiPattern {
        let simple_path = psi_element_of::<RsPath>().with("SimplePath", |element| {
            let Some(path) = element.as_node().cloned().and_then(RsPath::cast) else {
                return false;
            };
            path_kind_token(&path).is_some_and(|token| token.kind() == SyntaxKind::IDENTIFIER.raw())
                && path.path().is_none()
                && path.type_qual().is_none()
                && path.coloncolon().is_none()
                && !path
                    .syntax()
                    .ancestors()
                    .skip(1)
                    .any(|ancestor| RsUseSpeck::can_cast(ancestor.kind()))
        });
        psi_element().with_parent(simple_path)
    }

    /// `#[cfg()]`
    fn cfg_attribute_meta() -> PsiPattern {
        RsPsiPattern::root_meta_item_with_key(Some("cfg"), None)
    }

    /// `#[cfg_attr()]`
    fn cfg_attr_attribute_meta() -> PsiPattern {
        RsPsiPattern::root_meta_item_with_key(Some("cfg_attr"), None)
    }

    /// `#[doc(cfg())]`
    fn doc_cfg_attribute_meta() -> PsiPattern {
        RsPsiPattern::meta_item("cfg")
            .with_super_parent(2, RsPsiPattern::root_meta_item_with_key(Some("doc"), None))
    }

    /// ```text
    /// #[cfg_attr(condition, attr)]
    ///           //^
    /// ```
    fn cfg_attr_condition() -> PsiPattern {
        psi_element_of::<RsMetaItem>()
            .with_super_parent(2, RsPsiPattern::cfg_attr_attribute_meta())
            .with("firstItem", |element| {
                element
                    .parent()
                    .and_then(RsMetaItemArgs::cast)
                    .and_then(|args| args.meta_item_list().next())
                    .is_some_and(|first| element.as_node() == Some(first.syntax()))
            })
    }

    pub fn any_cfg_condition() -> PsiPattern {
        RsPsiPattern::cfg_attr_condition().or(psi_element_of::<RsMetaItem>().with_super_parent(
            2,
            RsPsiPattern::cfg_attribute_meta().or(RsPsiPattern::doc_cfg_attribute_meta()),
        ))
    }

    pub fn any_cfg_feature() -> PsiPattern {
        RsPsiPattern::any_cfg_key_value_flag("feature")
    }

    pub fn inside_crate_type_attr_value() -> PsiPattern {
        psi_element_of::<RsLitExpr>().with_parent(
            RsPsiPattern::root_meta_item_with_key(Some("crate_type"), None).with_context(
                "innerAttribute",
                |_, context| {
                    context
                        .get(&RsPsiPattern::META_ITEM_ATTR)
                        .is_some_and(|attr| RsInnerAttr::can_cast(attr.kind()))
                },
            ),
        )
    }

    /// ```text
    /// struct S {
    ///   /*here*/a: u32
    /// }
    /// ```
    fn named_field_visibility() -> PsiPattern {
        psi_element_of_kind(SyntaxKind::IDENTIFIER.raw()).with_parent(
            psi_element_of::<RsNamedFieldDecl>()
                .with(VisibilityOwnerField::NAME, VisibilityOwnerField::accepts),
        )
    }

    /// ```text
    /// struct S(/*here*/a: u32);
    /// ```
    fn tuple_field_visibility() -> PsiPattern {
        psi_element_of_kind(SyntaxKind::IDENTIFIER.raw()).with_parent(
            psi_element_of::<RsPath>().with_super_parent(
                2,
                psi_element_of::<RsTupleFieldDecl>()
                    .with(VisibilityOwnerField::NAME, VisibilityOwnerField::accepts),
            ),
        )
    }

    pub fn field_visibility() -> PsiPattern {
        RsPsiPattern::named_field_visibility().or(RsPsiPattern::tuple_field_visibility())
    }

    /// ```text
    /// fn foo(a: &'/*here*/static u32) {}
    /// ```
    pub fn lifetime_identifier() -> PsiPattern {
        psi_element_of_kind(SyntaxKind::QUOTE_IDENTIFIER.raw())
            .with_parent(psi_element_of::<RsLifetime>())
    }

    pub fn any_cfg_key_value_flag(flag: &str) -> PsiPattern {
        psi_element_of::<RsLitExpr>()
            .with_parent(RsPsiPattern::meta_item(flag))
            .inside(RsPsiPattern::any_cfg_condition())
    }

    /// A leaf literal inside [`RsPsiPattern::any_cfg_key_value_flag`] or an identifier at the
    /// same place:
    /// ```text
    /// #[cfg(some_flag = "foo")] // Works for "foo" (leaf literal)
    /// #[cfg(some_flag = foo)]   // Works for "foo" (leaf identifier)
    /// ```
    pub fn inside_any_cfg_flag_value(flag: &str) -> PsiPattern {
        let flag_name = flag.to_owned();
        let identifier_value = psi_element_of_kind(SyntaxKind::IDENTIFIER.raw())
            .with_parent(psi_element_of::<RsCompactTT>().with_parent(
                psi_element_of::<RsMetaItem>().inside(RsPsiPattern::any_cfg_condition()),
            ))
            .with(flag, move |element| {
                let eq = element.get_prev_non_comment_sibling();
                let flag_element = eq
                    .as_ref()
                    .and_then(PsiElementSyntaxElementExt::get_prev_non_comment_sibling);
                eq.is_some_and(|eq| eq.kind() == SyntaxKind::EQ.raw())
                    && flag_element.is_some_and(|element| element.text() == flag_name)
            });
        psi_element()
            .with_parent(RsPsiPattern::any_cfg_key_value_flag(flag))
            .or(identifier_value)
    }

    fn identifier_statement_beginning_pattern(start_words: &[&str]) -> PsiPattern {
        psi_element_of_kind(SyntaxKind::IDENTIFIER.raw()).and(
            RsPsiPattern::on_statement_beginning_with_start_words(start_words),
        )
    }

    pub fn declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_declaration_pattern()
            .and(RsPsiPattern::identifier_statement_beginning_pattern(&[]))
    }

    pub fn base_declaration_pattern() -> PsiPattern {
        psi_element().with_parent(or([
            psi_element_of::<RsPath>(),
            psi_element_of::<RsModItem>(),
            psi_element_of::<RsFile>(),
        ]))
    }

    pub fn base_trait_or_impl_declaration() -> PsiPattern {
        psi_element().with_parent(or([
            psi_element_of::<RsMembers>(),
            psi_element().with_parent(psi_element_of::<RsMembers>()),
        ]))
    }

    pub fn base_inherent_impl_declaration_pattern() -> PsiPattern {
        let members_in_inherent_impl = psi_element_of::<RsMembers>().with_parent(
            psi_element_of::<RsImplItem>().with("InherentImpl", |element| {
                element
                    .as_node()
                    .cloned()
                    .and_then(RsImplItem::cast)
                    .is_some_and(|impl_| impl_.trait_ref().is_none())
            }),
        );
        psi_element().with_parent(or([
            members_in_inherent_impl.clone(),
            psi_element().with_parent(members_in_inherent_impl),
        ]))
    }

    pub fn inherent_impl_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_inherent_impl_declaration_pattern()
            .and(RsPsiPattern::identifier_statement_beginning_pattern(&[]))
    }

    fn on_item<I: AstNode>() -> PsiPattern {
        RsPsiPattern::on_item_with_pattern(psi_element_of::<I>())
    }

    /// `pattern` matches the item owning the attribute.
    fn on_item_with_pattern(pattern: PsiPattern) -> PsiPattern {
        psi_element().with_super_parent(
            2,
            RsPsiPattern::root_meta_item_with_key(None, Some(pattern)),
        )
    }

    fn meta_item(key: &str) -> PsiPattern {
        let key = key.to_owned();
        psi_element_of::<RsMetaItem>().with("MetaItemName", move |element| {
            element
                .as_node()
                .and_then(meta_item_name)
                .is_some_and(|name| name == key)
        })
    }

    /// `key` is the required attribute name, `None` meaning any root attribute;
    /// `owner_pattern` adds requirements for the item owning the corresponding attribute.
    ///
    /// See `RsMetaItemExt::is_root_meta_item` and `RsAttrExt::owner`.
    pub fn root_meta_item_with_key(
        key: Option<&str>,
        owner_pattern: Option<PsiPattern>,
    ) -> PsiPattern {
        let meta_item_pattern = match key {
            Some(key) => RsPsiPattern::meta_item(key),
            None => psi_element_of::<RsMetaItem>(),
        };
        let root_meta_item = meta_item_pattern
            .with_context(RootMetaItemCondition::NAME, RootMetaItemCondition::accepts);
        match owner_pattern {
            Some(owner_pattern) => {
                root_meta_item.with_context("ownerPattern", move |_, context| {
                    let Some(attr) = context.get(&RsPsiPattern::META_ITEM_ATTR) else {
                        return false;
                    };
                    attr_owner(&attr)
                        .is_some_and(|owner| owner_pattern.accepts_in(&owner.into(), context))
                })
            }
            None => root_meta_item,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConstantKind {
    Static,
    MutStatic,
    Const,
}

fn constant_kind(element: &SyntaxElement) -> ConstantKind {
    let constant = element.as_node().cloned().and_then(RsConstant::cast);
    match constant {
        Some(constant) if constant.mut_().is_some() => ConstantKind::MutStatic,
        Some(constant) if constant.const_().is_some() => ConstantKind::Const,
        _ => ConstantKind::Static,
    }
}

fn root_of(element: &SyntaxElement) -> SyntaxNode {
    match element {
        SyntaxElement::Node(node) => node.root(),
        SyntaxElement::Token(token) => token
            .parent_ancestors()
            .last()
            .expect("invariant: a token always has a parent"),
    }
}

/// The token naming a path segment: an identifier or one of `self`, `super`, `Self`, `crate`.
fn path_kind_token(path: &RsPath) -> Option<SyntaxToken> {
    path.syntax()
        .children_with_tokens()
        .filter_map(SyntaxElement::into_token)
        .find(|token| {
            [
                SyntaxKind::IDENTIFIER,
                SyntaxKind::SELF,
                SyntaxKind::SUPER,
                SyntaxKind::CSELF,
                SyntaxKind::CRATE,
            ]
            .iter()
            .any(|kind| kind.raw() == token.kind())
        })
}

fn path_reference_name(path: &RsPath) -> Option<String> {
    path_kind_token(path).map(|token| unescape_identifier(token.text()).to_owned())
}

/// The identifier if the path of the meta item consists only of this identifier.
fn meta_item_name(meta: &SyntaxNode) -> Option<String> {
    let path = RsMetaItem::cast(meta.clone())?.path()?;
    if path.coloncolon().is_some() {
        return None;
    }
    path_reference_name(&path)
}

/// The element the attribute is attached to, see `RsAttrExt::owner`.
fn attr_owner(attr: &SyntaxNode) -> Option<SyntaxNode> {
    let parent = attr.parent()?;
    let owner = if RsOuterAttr::can_cast(attr.kind()) {
        parent
    } else if RsInnerAttr::can_cast(attr.kind()) {
        if RsMembers::can_cast(parent.kind()) {
            parent.parent()?
        } else if RsBlock::can_cast(parent.kind()) {
            match parent.parent() {
                Some(grandparent) if RsFunction::can_cast(grandparent.kind()) => grandparent,
                _ => parent,
            }
        } else {
            parent
        }
    } else {
        return None;
    };
    AnyRsDocAndAttributeOwner::can_cast(owner.kind()).then_some(owner)
}

/// See `RsMetaItemExt::is_root_meta_item`.
fn is_root_meta_item(meta: &SyntaxNode, context: &ProcessingContext) -> bool {
    if let Some(parent) = meta.parent()
        && (RsOuterAttr::can_cast(parent.kind()) || RsInnerAttr::can_cast(parent.kind()))
    {
        context.put(&RsPsiPattern::META_ITEM_ATTR, parent);
        return true;
    }
    is_cfg_attr_body(meta, context)
}

/// ```text
/// #[cfg_attr(condition, attr)]
///                     //^
/// ```
fn is_cfg_attr_body(meta: &SyntaxNode, context: &ProcessingContext) -> bool {
    let Some(args) = meta.parent().and_then(RsMetaItemArgs::cast) else {
        return false;
    };
    let Some(parent_meta) = args.syntax().parent() else {
        return false;
    };
    if !RsMetaItem::can_cast(parent_meta.kind()) || !is_cfg_attr_meta_item(&parent_meta, context) {
        return false;
    }
    let condition_part = args.meta_item_list().next();
    condition_part.is_none_or(|condition| condition.syntax() != meta)
}

/// `#[cfg_attr()]`
fn is_cfg_attr_meta_item(meta: &SyntaxNode, context: &ProcessingContext) -> bool {
    meta_item_name(meta).is_some_and(|name| name == "cfg_attr") && is_root_meta_item(meta, context)
}

fn can_be_proc_macro_call(derived_trait: &PsiPattern, meta: &SyntaxNode) -> bool {
    can_be_custom_derive(derived_trait, meta) || can_be_proc_macro_attribute_call(meta)
}

fn can_be_custom_derive(derived_trait: &PsiPattern, meta: &SyntaxNode) -> bool {
    derived_trait.accepts(&meta.clone().into())
        && meta_item_name(meta)
            .and_then(|name| KNOWN_DERIVABLE_TRAITS.get(name.as_str()).copied())
            .is_none_or(|known| !known.is_std())
}

fn can_be_proc_macro_attribute_call(meta: &SyntaxNode) -> bool {
    let context = ProcessingContext::new();
    if !is_root_meta_item(meta, &context) {
        return false;
    }
    let Some(attr) = context.get(&RsPsiPattern::META_ITEM_ATTR) else {
        return false;
    };
    if !RsOuterAttr::can_cast(attr.kind()) {
        return false;
    }
    if !attr_owner(&attr).is_some_and(|owner| AnyRsAttrProcMacroOwner::can_cast(owner.kind())) {
        return false;
    }

    match meta_item_name(meta) {
        None => {
            let Some(mut base) = RsMetaItem::cast(meta.clone()).and_then(|meta| meta.path()) else {
                return false;
            };
            while let Some(qualifier) = base.path() {
                base = qualifier;
            }
            path_reference_name(&base)
                .is_some_and(|base| !RS_BUILTIN_TOOL_ATTRIBUTES.contains(&base.as_str()))
        }
        Some(name) => !RS_BUILTIN_ATTRIBUTES.contains_key(name.as_str()),
    }
}

struct OnStatementBeginning {
    start_words: Vec<String>,
}

impl OnStatementBeginning {
    const NAME: &str = "on statement beginning";

    fn new(start_words: &[&str]) -> OnStatementBeginning {
        OnStatementBeginning {
            start_words: start_words.iter().map(|word| (*word).to_owned()).collect(),
        }
    }

    fn accepts(&self, element: &SyntaxElement) -> bool {
        let prev = element.prev_visible_or_new_line();
        if self.start_words.is_empty() {
            prev.is_none_or(|prev| {
                prev.kind() == SyntaxKind::WHITE_SPACE.raw()
                    || STATEMENT_BOUNDARIES.contains(prev.kind())
            })
        } else {
            prev.is_some_and(|prev| self.start_words.iter().any(|word| word == prev.text()))
        }
    }
}

/// See `RsMetaItemExt::is_root_meta_item`.
struct RootMetaItemCondition;

impl RootMetaItemCondition {
    const NAME: &str = "rootMetaItem";

    fn accepts(meta: &SyntaxElement, context: &ProcessingContext) -> bool {
        meta.as_node()
            .is_some_and(|meta| is_root_meta_item(meta, context))
    }
}

/// A field declaration of a struct (not of an enum variant) without a visibility.
struct VisibilityOwnerField;

impl VisibilityOwnerField {
    const NAME: &str = "visibilityOwnerField";

    fn accepts(field: &SyntaxElement) -> bool {
        let Some(node) = field.as_node() else {
            return false;
        };
        let vis = if let Some(field) = RsNamedFieldDecl::cast(node.clone()) {
            field.vis()
        } else if let Some(field) = RsTupleFieldDecl::cast(node.clone()) {
            field.vis()
        } else {
            return false;
        };
        let owner = node.ancestors().skip(1).find(|ancestor| {
            RsStructItem::can_cast(ancestor.kind()) || RsEnumVariant::can_cast(ancestor.kind())
        });
        let in_enum_variant = owner.is_some_and(|owner| RsEnumVariant::can_cast(owner.kind()));
        !in_enum_variant && vis.is_none()
    }
}

pub trait RsPsiPatternPsiPatternExt {
    /// Requires the ancestor `level` steps up to be a node of type `I`.
    fn with_super_parent_of_type<I: AstNode>(self, level: usize) -> PsiPattern;
}

impl RsPsiPatternPsiPatternExt for PsiPattern {
    fn with_super_parent_of_type<I: AstNode>(self, level: usize) -> PsiPattern {
        self.with_super_parent(level, psi_element_of::<I>())
    }
}

pub trait RsPsiPatternPsiElementExt {
    /// The nearest preceding leaf that is neither a comment, nor an error element, nor a
    /// whitespace without a line break.
    fn prev_visible_or_new_line(&self) -> Option<SyntaxToken>;
}

impl RsPsiPatternPsiElementExt for SyntaxElement {
    fn prev_visible_or_new_line(&self) -> Option<SyntaxToken> {
        std::iter::successors(self.prev_token(), SyntaxToken::prev_token).find(|token| {
            let kind = token.kind();
            !RS_COMMENTS.contains(kind)
                && (kind != SyntaxKind::WHITE_SPACE.raw() || token.text().contains('\n'))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psi::element::test_utils::{add_file, db_with_stubs};

    fn named(name: &'static str) -> DbPsiPattern {
        DbPsiPattern::new(
            psi_element_of::<RsStructItem>(),
            name,
            move |_, element, _| {
                element
                    .as_node()
                    .and_then(|it| RsStructItem::cast(it.clone()))
                    .and_then(|it| it.identifier())
                    .is_some_and(|it| it.text() == name)
            },
        )
    }

    #[test]
    fn or_accepts_elements_of_either_pattern() {
        let db = db_with_stubs();
        let file_id = add_file(
            &db,
            "/main.rs",
            "struct Foo; struct Bar; struct Baz; fn foo() {}",
        );
        let root = db.rust_syntax(file_id).unwrap();
        let elements: Vec<SyntaxElement> = root
            .descendants()
            .filter(|it| RsStructItem::can_cast(it.kind()) || RsFunction::can_cast(it.kind()))
            .map(SyntaxElement::Node)
            .collect();

        let pattern = named("Foo").or(named("Bar"));
        let accepted: Vec<bool> = elements.iter().map(|it| pattern.accepts(&db, it)).collect();
        assert_eq!(accepted, [true, true, false, false]);

        let any = DbPsiPattern::any([named("Baz"), named("Foo"), named("Qux")]);
        let accepted: Vec<bool> = elements.iter().map(|it| any.accepts(&db, it)).collect();
        assert_eq!(accepted, [true, false, true, false]);

        assert!(!DbPsiPattern::any([]).accepts(&db, &elements[0]));
    }
}
