//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/RsPsiPattern.kt

use std::fmt;
use std::sync::Arc;

use rover_base::user_data::Key;
use rover_db::RoverDb;
use rover_syntax::ast_ext::AstExt;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsConstant, RsEnumItem, RsEnumVariant, RsExternCrateItem, RsForExpr, RsForeignModItem,
    RsFunction, RsImplItem, RsIncludeMacroArgument, RsInnerAttr, RsLambdaExpr, RsLifetime,
    RsLitExpr, RsLoopExpr, RsMacro, RsMembers, RsMetaItem, RsMetaItemArgs, RsModDeclItem,
    RsModItem, RsNamedFieldDecl, RsOuterAttr, RsPath, RsStructItem, RsTraitItem, RsTupleFieldDecl,
    RsTupleFields, RsWhileExpr,
};
use rover_syntax::parser::RsFile;
use rover_syntax::pattern::{
    ProcessingContext, PsiPattern, or, psi_element, psi_element_of, psi_element_of_kind,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::token_set::TokenSet;

const STATEMENT_BOUNDARIES: TokenSet = TokenSet::new(&[
    SyntaxKind::SEMICOLON.raw(),
    SyntaxKind::LBRACE.raw(),
    SyntaxKind::RBRACE.raw(),
]);

const LINT_ATTRIBUTES: &[&str] = &["allow", "warn", "deny", "forbid"];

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
        todo!()
    }

    pub fn on_static_mut() -> PsiPattern {
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
    }

    pub fn lint_attribute_meta_item() -> PsiPattern {
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
    }

    /// `key` is the required attribute name, `None` meaning any root attribute;
    /// `owner_pattern` adds requirements for the item owning the corresponding attribute.
    ///
    /// See `RsMetaItemExt::is_root_meta_item` and `RsAttrExt::owner`.
    pub fn root_meta_item_with_key(
        key: Option<&str>,
        owner_pattern: Option<PsiPattern>,
    ) -> PsiPattern {
        todo!()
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
        todo!()
    }
}

/// See `RsMetaItemExt::is_root_meta_item`.
struct RootMetaItemCondition;

impl RootMetaItemCondition {
    const NAME: &str = "rootMetaItem";

    fn accepts(meta: &SyntaxElement, context: &ProcessingContext) -> bool {
        todo!()
    }
}

/// A field declaration of a struct (not of an enum variant) without a visibility.
struct VisibilityOwnerField;

impl VisibilityOwnerField {
    const NAME: &str = "visibilityOwnerField";

    fn accepts(field: &SyntaxElement) -> bool {
        todo!()
    }
}

/// Puts the matched element into the processing context under `context_name`.
pub fn psi_element_with_context_name<I: AstNode>(context_name: &'static str) -> PsiPattern {
    psi_element_of::<I>().with_context("putIntoContext", move |element, context| {
        context.put(&Key::<SyntaxElement>::new(context_name), element.clone());
        true
    })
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
        todo!()
    }
}
