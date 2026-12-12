//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsKeywordCompletionContributor.kt

use std::cell::RefCell;
use std::iter;
use std::sync::Arc;

use rover_base::text::TextSize;
use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::RsReferenceElement;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsEnumItem, RsExpr, RsFunction, RsIfExpr, RsImplItem, RsLetDecl, RsLifetimeParameter,
    RsMatchExpr, RsMembers, RsModItem, RsPatStruct, RsPath, RsPathExpr, RsPathType, RsRetType,
    RsStructItem, RsStructLiteral, RsStructLiteralBody, RsTraitItem, RsTupleFields, RsTypeAlias,
    RsTypeParameter, RsTypeParameterList, RsTypeReference, RsUseItem, RsUseSpeck,
    RsValueParameterList,
};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::pattern::{
    ProcessingContext, PsiPattern, or, psi_element, psi_element_of, psi_element_of_kind,
};
use rover_syntax::red::{Direction, SyntaxElement, SyntaxNode};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::RS_COMMENTS;
use smol_str::SmolStr;

use crate::completion::lookup_elements::{
    LookupElementsInsertionContextExt, LookupElementsLookupElementExt,
};
use crate::completion::rs_completion_contributor::{
    RsCompletionContributor, extend_with_db_pattern,
};
use crate::completion::rs_keyword_completion_provider::RsKeywordCompletionProvider;
use crate::completion::rs_lookup_element::{KeywordKind, RsLookupElementProperties};
use crate::framework::ActionContext;
use crate::framework::completion::{
    CompletionContributor, CompletionParameters, CompletionProvider, CompletionProviders,
    CompletionResultSet, CompletionType, InsertionContext, LookupElement,
};
use crate::framework::editor::{Editor, TemplateExpression};
use crate::template::postfix::match_postfix_template::fill_match_arms;
use crate::utils::template::editor_ext::EditorExtExt;

/// Completes Rust keywords.
pub struct RsKeywordCompletionContributor {
    providers: CompletionProviders,
}

impl RsKeywordCompletionContributor {
    pub const CONDITION_KEYWORDS: &'static [&'static str] = &["if", "match"];

    /// The tokens that can be a part of a visibility modifier.
    pub const RS_VIS_ALLOWED_TOKENS: TokenSet = TokenSet::new(&[
        SyntaxKind::PUB.raw(),
        SyntaxKind::LPAREN.raw(),
        SyntaxKind::SUPER.raw(),
        SyntaxKind::CRATE.raw(),
        SyntaxKind::SELF.raw(),
        SyntaxKind::COLONCOLON.raw(),
        SyntaxKind::IN.raw(),
        SyntaxKind::PATH.raw(),
        SyntaxKind::IDENTIFIER.raw(),
        SyntaxKind::RPAREN.raw(),
        SyntaxKind::WHITE_SPACE.raw(),
        SyntaxKind::ERROR.raw(),
    ])
    .union(RS_COMMENTS);

    pub fn new() -> RsKeywordCompletionContributor {
        let providers = RefCell::new(CompletionProviders::new());
        let basic = Some(CompletionType::Basic);
        let extend = |pattern: PsiPattern, provider: Arc<dyn CompletionProvider>| {
            providers.borrow_mut().extend(basic, pattern, provider);
        };
        let extend_db = |pattern: DbPsiPattern, provider: Arc<dyn CompletionProvider>| {
            extend_with_db_pattern(&mut providers.borrow_mut(), basic, pattern, provider);
        };
        let keywords = |keywords: &[&str]| Arc::new(RsKeywordCompletionProvider::new(keywords));

        extend(
            RsPsiPattern::declaration_pattern(),
            keywords(&[
                "const", "async", "enum", "extern", "fn", "impl", "mod", "static", "struct",
                "trait", "type", "union", "unsafe", "use",
            ]),
        );
        extend(
            Self::after_vis_declaration_pattern(),
            keywords(&[
                "const", "async", "enum", "extern", "fn", "mod", "static", "struct", "trait",
                "type", "union", "unsafe", "use",
            ]),
        );
        extend(
            Self::extern_declaration_pattern(),
            keywords(&["crate", "fn"]),
        );
        extend(
            Self::unsafe_declaration_pattern(),
            keywords(&["fn", "impl", "trait", "extern"]),
        );
        extend_db(
            Self::new_code_statement_pattern(),
            keywords(&["return", "let"]),
        );
        extend_db(Self::let_pattern(), keywords(&["mut"]));
        extend_db(
            Self::loop_flow_command_pattern(),
            keywords(&["break", "continue"]),
        );
        extend(Self::where_pattern(), keywords(&["where"]));
        extend(
            Self::const_parameter_beginning_pattern(),
            keywords(&["const"]),
        );
        extend(
            Self::inherent_impl_declaration_pattern(),
            keywords(&["async"]),
        );
        extend(Self::struct_literal_path_pattern(), keywords(&["async"]));
        extend(
            Self::trait_or_impl_declaration_pattern(),
            keywords(&["const", "fn", "type", "unsafe"]),
        );
        extend(
            Self::unsafe_trait_or_impl_declaration_pattern(),
            keywords(&["fn"]),
        );
        extend(Self::async_declaration_pattern(), keywords(&["fn"]));
        extend(
            Self::after_vis_inherent_impl_declaration_pattern(),
            keywords(&["const", "fn", "type", "unsafe"]),
        );
        extend_db(Self::as_pattern(), keywords(&["as"]));

        extend(Self::if_else_pattern(), Arc::new(ElseCompletionProvider));
        extend(Self::after_let_decl(), Arc::new(LetElseCompletionProvider));
        extend_db(
            Self::path_expression_pattern(),
            Arc::new(ConditionKeywordsCompletionProvider),
        );
        extend_db(
            Self::path_expression_pattern(),
            Arc::new(AsyncBlockCompletionProvider),
        );

        extend(
            Self::path_type_pattern(),
            Arc::new(FnTypeCompletionProvider),
        );

        extend(Self::after_if_or_while_pattern(), keywords(&["let"]));
        extend_db(Self::after_impl_trait_pattern(), keywords(&["for"]));

        RsKeywordCompletionContributor {
            providers: providers.into_inner(),
        }
    }

    /// An `if`/`match`/`else if` keyword followed by ` f {  }`, where `f` is replaced by a
    /// template.
    fn condition_lookup_element(keyword: &str) -> LookupElement {
        let keyword = SmolStr::new(keyword);
        LookupElement::create(keyword.clone())
            .bold()
            .with_tail_text(" {...}", false)
            .with_insert_handler(
                move |context: &mut InsertionContext<'_>, _: &LookupElement| {
                    RsKeywordCompletionContributor::condition_lookup_element_handle_insert(
                        context, &keyword,
                    );
                },
            )
    }

    fn condition_lookup_element_handle_insert(context: &mut InsertionContext<'_>, keyword: &str) {
        let db = context.db;
        // Make sure the document is reflected in the syntax tree the element is looked up in.
        if context.commit_document().is_err() {
            return;
        }
        let element = match keyword {
            "if" | "else if" => context
                .get_element_of_type::<PsiNode<RsIfExpr>>(false)
                .map(|it| it.psi()),
            "match" => context
                .get_element_of_type::<PsiNode<RsMatchExpr>>(false)
                .map(|it| it.psi()),
            _ => None,
        };
        let Some(element) = element else {
            return;
        };
        let kind = element.raw_kind();
        let start = element.text_range().start();

        let in_let_decl = element
            .parent(db)
            .is_some_and(|parent| parent.kind() == SyntaxKind::LET_DECL);
        let semicolon = if in_let_decl && !context.next_char_is(';') {
            ";"
        } else {
            ""
        };
        // `f` is the condition expression which is replaced by the template
        let offset = context.selection_end_offset();
        if context
            .editor
            .insert_string(offset, &format!(" f {{  }}{semicolon}"))
            .is_err()
            || context.commit_document().is_err()
        {
            return;
        }

        let Some(element) = db
            .rust_syntax(context.editor.file_id())
            .and_then(|root| find_element_at(&root, start, kind))
        else {
            return;
        };
        let expr = if let Some(if_expr) = RsIfExpr::cast(element.clone()) {
            if_expr.condition().and_then(|condition| condition.expr())
        } else {
            RsMatchExpr::cast(element.clone()).and_then(|match_expr| match_expr.expr())
        };
        let Some(expr) = expr else {
            return;
        };
        let marker = context.editor.create_range_marker(element.text_range());
        let element = PsiNode::new(RsNode::from(element));
        let expr = PsiNode::new(expr);
        let Some(mut builder) = context.editor.new_template_builder(db, &element) else {
            context.editor.dispose_range_marker(marker);
            return;
        };
        builder
            .replace_element_expression(db, &expr, TemplateExpression::Constant(String::new()))
            .with_finish_action(move |db, editor| {
                let range = editor.marker_range(marker);
                editor.dispose_range_marker(marker);
                if let Some(range) = range {
                    Self::after_condition_entered(db, editor, range.start(), kind);
                }
            });
        builder.run_inline(db);
    }

    /// Moves the caret into the block of the `if` or `match` at `start` once its condition is
    /// entered, and adds the arms of the `match`.
    fn after_condition_entered(
        db: &RoverDb,
        editor: &mut Editor,
        start: TextSize,
        kind: RawSyntaxKind,
    ) {
        let Some(element) = db
            .rust_syntax(editor.file_id())
            .and_then(|root| find_element_at(&root, start, kind))
        else {
            return;
        };
        editor.move_caret_to_offset(element.text_range().end() - TextSize::of(" }"));
        if let Some(match_expr) = RsMatchExpr::cast(element)
            && !db.is_dumb_mode()
        {
            let mut ctx = ActionContext::new(db).with_editor(editor);
            fill_match_arms(&mut ctx, &PsiNode::new(match_expr));
            if let Err(error) = ctx.commit() {
                tracing::warn!("cannot commit the arms of the `match`: {error}");
            }
        }
    }

    /// A keyword followed by a block, like `async {  }`.
    fn lambda_lookup_element(lookup_string: &str) -> LookupElement {
        let lookup_string = SmolStr::new(lookup_string);
        LookupElement::create(lookup_string.clone())
            .bold()
            .with_tail_text(" {...}", false)
            .with_insert_handler(
                move |context: &mut InsertionContext<'_>, _: &LookupElement| {
                    let is_let_expr = is_let_initializer(context, &lookup_string);
                    let has_semicolon = context.next_char_is(';');

                    let mut tail = String::from(" {  }");
                    if is_let_expr && !has_semicolon {
                        tail.push(';');
                    }
                    insert_at_selection_end_and_move_caret(context, &tail, 3);
                },
            )
    }

    fn else_lookup_element() -> LookupElement {
        LookupElement::create("else")
            .bold()
            .with_tail_text(" {...}", false)
            .with_insert_handler(|context: &mut InsertionContext<'_>, _: &LookupElement| {
                insert_at_selection_end_and_move_caret(context, " {  }", 3);
            })
    }

    fn after_use_item_without_grouping_without_wildcard() -> PsiPattern {
        let use_item = psi_element_of::<RsUseItem>().with(
            "afterUseItemWithoutGroupingWithoutWildcard",
            |element| {
                element
                    .as_node()
                    .cloned()
                    .and_then(RsUseItem::cast)
                    .and_then(|item| item.use_speck())
                    .is_none_or(|speck| speck.mul().is_none() && speck.use_group().is_none())
            },
        );
        psi_element().with_prev_sibling_skipping(RsPsiPattern::whitespace(), use_item)
    }

    fn inside_use_group_after_identifier_without_wildcard() -> PsiPattern {
        let use_speck = psi_element_of::<RsUseSpeck>().with(
            "insideUseGroupAfterIdentifierWithoutWildcard",
            |element| {
                element
                    .as_node()
                    .cloned()
                    .and_then(RsUseSpeck::cast)
                    .is_some_and(|speck| speck.mul().is_none())
            },
        );
        psi_element().with_ancestor(
            2,
            psi_element().with_prev_sibling_skipping(
                RsPsiPattern::whitespace().or(RsPsiPattern::error()),
                use_speck,
            ),
        )
    }

    fn after_vis_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_declaration_pattern().and(Self::after_vis())
    }

    fn extern_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_declaration_pattern().and(Self::statement_beginning_pattern(&["extern"]))
    }

    fn unsafe_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_declaration_pattern().and(Self::statement_beginning_pattern(&["unsafe"]))
    }

    fn new_code_statement_pattern() -> DbPsiPattern {
        Self::base_code_statement_pattern(Self::statement_beginning_pattern(&[]))
    }

    fn let_pattern() -> DbPsiPattern {
        Self::base_code_statement_pattern(Self::statement_beginning_pattern(&["let"]))
    }

    fn loop_flow_command_pattern() -> DbPsiPattern {
        let syntactic = RsPsiPattern::in_any_loop().and(
            Self::new_code_statement_pattern()
                .pattern()
                .clone()
                .or(Self::path_expression_pattern().pattern().clone()),
        );
        Self::inside_function(syntactic)
    }

    fn base_code_statement_pattern(pattern: PsiPattern) -> DbPsiPattern {
        Self::inside_function(
            pattern
                .and_not(psi_element().with_parent(psi_element_of::<RsModItem>()))
                .and_not(
                    psi_element().with_super_parent(2, psi_element_of::<RsStructLiteralBody>()),
                )
                .and_not(psi_element().with_super_parent(3, psi_element_of::<RsPatStruct>())),
        )
    }

    /// `pattern.inside(psiElement<RsFunction>())`, where the function is searched among the
    /// contexts of the element (see [`is_inside_function`]), so that a code fragment created in
    /// a function, such as the input of the Rust console, is inside it.
    fn inside_function(pattern: PsiPattern) -> DbPsiPattern {
        DbPsiPattern::new(pattern, "inside", |db, element, _| {
            is_inside_function(db, element)
        })
    }

    fn statement_beginning_pattern(start_words: &[&str]) -> PsiPattern {
        psi_element_of_kind(SyntaxKind::IDENTIFIER.raw()).and(
            RsPsiPattern::on_statement_beginning_with_start_words(start_words),
        )
    }

    fn if_else_pattern() -> PsiPattern {
        let brace_after_if = psi_element_of_kind(SyntaxKind::RBRACE.raw())
            .with_super_parent(2, psi_element_of_kind(SyntaxKind::IF_EXPR.raw()));
        psi_element().after_leaf_skipping(RsPsiPattern::whitespace(), brace_after_if)
    }

    fn as_pattern() -> DbPsiPattern {
        let after_use = Self::after_use_item_without_grouping_without_wildcard();
        let inside_use_group = Self::inside_use_group_after_identifier_without_wildcard();
        let syntactic = Self::after_expr()
            .or(after_use.clone())
            .or(inside_use_group.clone());
        DbPsiPattern::new(syntactic, "asPattern", move |db, element, context| {
            after_use.accepts_in(element, context)
                || inside_use_group.accepts_in(element, context)
                || !is_in_macro_call(db, element)
        })
    }

    fn after_let_decl() -> PsiPattern {
        let with_semicolon = with_last_child_skipping(
            psi_element(),
            RsPsiPattern::whitespace(),
            psi_element_of_kind(SyntaxKind::SEMICOLON.raw()),
        );
        let let_pattern = psi_element_of::<RsLetDecl>().and_not(with_semicolon);
        let parent =
            psi_element().with_prev_sibling_skipping(RsPsiPattern::whitespace(), let_pattern);
        psi_element()
            // let _ = ... /*caret*/
            .with_super_parent(2, parent.clone())
            // let _ = ... /*caret*/;
            .or(psi_element().with_super_parent(3, parent))
    }

    fn where_pattern() -> PsiPattern {
        let error = RsPsiPattern::error;
        let type_parameters = || psi_element_of::<RsTypeParameterList>();

        let function = with_last_child_skipping(
            psi_element_of::<RsFunction>(),
            error(),
            or([
                psi_element_of::<RsValueParameterList>(),
                psi_element_of::<RsRetType>(),
            ]),
        )
        .and(or([
            psi_element().with_child(type_parameters()),
            psi_element().with_parent(psi_element_of::<RsMembers>()),
        ]));

        let struct_ = with_last_child_skipping(
            psi_element_of::<RsStructItem>().with_child(type_parameters()),
            error(),
            or([type_parameters(), psi_element_of::<RsTupleFields>()]),
        );

        let enum_ =
            with_last_child_skipping(psi_element_of::<RsEnumItem>(), error(), type_parameters());

        let type_alias =
            with_last_child_skipping(psi_element_of::<RsTypeAlias>(), error(), type_parameters())
                .and_not(psi_element().with_parent(psi_element_of::<RsMembers>()));

        let trait_ = with_last_child_skipping(
            psi_element_of::<RsTraitItem>(),
            error(),
            or([
                psi_element_of_kind(SyntaxKind::IDENTIFIER.raw()),
                type_parameters(),
            ]),
        );

        let impl_ = with_last_child_skipping(
            psi_element_of::<RsImplItem>(),
            error(),
            psi_element_of::<RsTypeReference>(),
        );

        psi_element().with_prev_sibling_skipping(
            RsPsiPattern::whitespace(),
            or([function, struct_, enum_, type_alias, trait_, impl_]),
        )
    }

    fn path_expression_pattern() -> DbPsiPattern {
        let parent = psi_element_of::<RsPath>().with("RsPath", |element| {
            element
                .as_node()
                .cloned()
                .and_then(RsPath::cast)
                .is_some_and(|path| path.path().is_none() && path.type_qual().is_none())
        });

        Self::inside_function(
            psi_element_of_kind(SyntaxKind::IDENTIFIER.raw())
                .with_parent(parent)
                .with_super_parent(2, psi_element_of::<RsPathExpr>()),
        )
    }

    fn path_type_pattern() -> PsiPattern {
        let parent = psi_element_of::<RsPath>().with("RsPath", |element| {
            let Some(path) = element.as_node().cloned().and_then(RsPath::cast) else {
                return false;
            };
            let identifier = path.identifier().map(SyntaxElement::Token);
            path.syntax().first_child_or_token() == identifier
                && path.syntax().last_child_or_token() == identifier
        });

        psi_element_of_kind(SyntaxKind::IDENTIFIER.raw())
            .with_parent(parent)
            .with_super_parent(2, psi_element_of::<RsPathType>())
    }

    fn const_parameter_beginning_pattern() -> PsiPattern {
        let parent =
            psi_element_of::<RsTypeParameter>().with("RsConstParameterBeginning", |element| {
                let left_sibling = iter::successors(
                    element.prev_sibling_or_token(),
                    SyntaxElement::prev_sibling_or_token,
                )
                .find(|sibling| sibling.kind() != SyntaxKind::WHITE_SPACE.raw());
                if left_sibling.is_some_and(|sibling| {
                    sibling.kind() != SyntaxKind::LT.raw()
                        && sibling.kind() != SyntaxKind::COMMA.raw()
                }) {
                    return false;
                }

                let right_sibling = iter::successors(
                    element.next_sibling_or_token(),
                    SyntaxElement::next_sibling_or_token,
                )
                .find(|sibling| {
                    sibling
                        .as_node()
                        .is_some_and(|node| node.kind() != SyntaxKind::ERROR.raw())
                });
                !right_sibling.is_some_and(|sibling| {
                    RsTypeParameter::can_cast(sibling.kind())
                        || RsLifetimeParameter::can_cast(sibling.kind())
                })
            });

        psi_element_of_kind(SyntaxKind::IDENTIFIER.raw()).with_parent(parent)
    }

    fn trait_or_impl_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_trait_or_impl_declaration().and(Self::statement_beginning_pattern(&[]))
    }

    fn inherent_impl_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_inherent_impl_declaration_pattern()
            .and(Self::statement_beginning_pattern(&[]))
    }

    fn struct_literal_path_pattern() -> PsiPattern {
        RsPsiPattern::simple_path_pattern()
            .with_super_parent(2, psi_element_of::<RsStructLiteral>())
    }

    fn async_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_declaration_pattern()
            .or(RsPsiPattern::base_inherent_impl_declaration_pattern())
            .and(Self::statement_beginning_pattern(&["async"]))
    }

    fn unsafe_trait_or_impl_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_trait_or_impl_declaration()
            .and(Self::statement_beginning_pattern(&["unsafe"]))
    }

    fn after_vis_inherent_impl_declaration_pattern() -> PsiPattern {
        RsPsiPattern::base_inherent_impl_declaration_pattern().and(Self::after_vis())
    }

    fn after_if_or_while_pattern() -> PsiPattern {
        Self::after_if_pattern().or(Self::after_while_pattern())
    }

    fn after_if_pattern() -> PsiPattern {
        after_leaf(
            psi_element(),
            psi_element_of_kind(SyntaxKind::IF.raw())
                .with_parent(psi_element_of_kind(SyntaxKind::IF_EXPR.raw())),
        )
    }

    fn after_while_pattern() -> PsiPattern {
        after_leaf(
            psi_element(),
            psi_element_of_kind(SyntaxKind::WHILE.raw())
                .with_parent(psi_element_of_kind(SyntaxKind::WHILE_EXPR.raw())),
        )
    }

    /// After `impl Trait` in an impl header; in dumb mode the path is assumed to be a trait.
    fn after_impl_trait_pattern() -> DbPsiPattern {
        let impl_ = with_last_child_skipping(
            psi_element_of::<RsImplItem>(),
            RsPsiPattern::error(),
            psi_element_of::<RsPathType>(),
        );
        let syntactic = psi_element().with_prev_sibling_skipping(RsPsiPattern::whitespace(), impl_);
        DbPsiPattern::new(syntactic, "isTrait", |db, element, _| {
            let Some(path_type) = impl_trait_path_type(element) else {
                return false;
            };
            if db.is_dumb_mode() {
                // Considering that `impl Struct for` (where `Struct` is a struct, not a trait) is
                // invalid code, it will not be written often.
                // So we can assume that a trait is specified.
                return true;
            }
            path_type
                .path()
                .and_then(|path| PsiNode::new(path).reference(db))
                .and_then(|reference| reference.resolve(db))
                .is_some_and(|resolved| resolved.cast::<PsiNode<RsTraitItem>>().is_some())
        })
    }

    /// After a `pub` visibility modifier.
    fn after_vis() -> PsiPattern {
        psi_element().with("afterVis", |element| {
            let last =
                iter::successors(Some(element.clone()), SyntaxElement::prev_sibling_or_token)
                    .take_while(|sibling| {
                        RsKeywordCompletionContributor::RS_VIS_ALLOWED_TOKENS
                            .contains(sibling.kind())
                            || RsPath::can_cast(sibling.kind())
                    })
                    .filter(|sibling| {
                        sibling.kind() != SyntaxKind::WHITE_SPACE.raw()
                            && !RS_COMMENTS.contains(sibling.kind())
                    })
                    .last();
            last.is_some_and(|sibling| sibling.kind() == SyntaxKind::PUB.raw())
        })
    }

    /// After a leaf that ends an expression.
    fn after_expr() -> PsiPattern {
        let skip = RsPsiPattern::error().or(RsPsiPattern::whitespace());
        let previous_leaf_is_inside_expr = psi_element().with("previousLeafIsInsideExpr", |leaf| {
            let leaf_end = leaf.text_range().end();
            leaf.parent().is_some_and(|parent| {
                parent.ancestors().any(|ancestor| {
                    RsExpr::can_cast(ancestor.kind()) && ancestor.text_range().end() == leaf_end
                })
            })
        });
        psi_element().with_prev_leaf_skipping(skip, previous_leaf_is_inside_expr)
    }
}

impl Default for RsKeywordCompletionContributor {
    fn default() -> RsKeywordCompletionContributor {
        RsKeywordCompletionContributor::new()
    }
}

impl CompletionContributor for RsKeywordCompletionContributor {
    fn fill_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        result: &mut CompletionResultSet,
    ) {
        let mut result = RsCompletionContributor::with_rust_sorter(parameters, result);
        self.providers
            .fill_completion_variants(db, parameters, &mut result);
    }
}

/// Completes `else` (preferred) and `else if` after the block of an `if`.
struct ElseCompletionProvider;

impl CompletionProvider for ElseCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let else_builder = RsKeywordCompletionContributor::else_lookup_element();
        let else_if_builder = RsKeywordCompletionContributor::condition_lookup_element("else if");
        // `else` is more common than `else if`
        result.add_element(else_builder.to_keyword_element(KeywordKind::ElseBranch));
        result.add_element(else_if_builder.to_keyword_element(KeywordKind::Keyword));
    }
}

/// Completes `else` after the initializer of a `let` declaration.
struct LetElseCompletionProvider;

impl CompletionProvider for LetElseCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let else_builder = RsKeywordCompletionContributor::else_lookup_element();
        result.add_element(else_builder.to_keyword_element(KeywordKind::Keyword));
    }
}

/// Completes the [`RsKeywordCompletionContributor::CONDITION_KEYWORDS`] in path expressions.
struct ConditionKeywordsCompletionProvider;

impl CompletionProvider for ConditionKeywordsCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        for keyword in RsKeywordCompletionContributor::CONDITION_KEYWORDS {
            result.add_element(
                RsKeywordCompletionContributor::condition_lookup_element(keyword)
                    .to_keyword_element(KeywordKind::Keyword),
            );
        }
    }
}

/// Completes `async {  }` in path expressions.
struct AsyncBlockCompletionProvider;

impl CompletionProvider for AsyncBlockCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        result.add_element(
            RsKeywordCompletionContributor::lambda_lookup_element("async")
                .to_keyword_element(KeywordKind::Keyword),
        );
    }
}

/// Completes the function pointer type `fn()` in type paths.
struct FnTypeCompletionProvider;

impl CompletionProvider for FnTypeCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        _parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let lookup = LookupElement::create("fn")
            .bold()
            .with_tail_text("()", false)
            .with_insert_handler(|context: &mut InsertionContext<'_>, _: &LookupElement| {
                insert_at_selection_end_and_move_caret(context, "()", 1);
            })
            .to_rs_lookup_element(RsLookupElementProperties::default());
        result.add_element(lookup);
    }
}

/// Inserts `text` after the completed text and moves the caret `caret_shift` characters from the
/// position it was at.
fn insert_at_selection_end_and_move_caret(
    context: &mut InsertionContext<'_>,
    text: &str,
    caret_shift: i64,
) {
    let offset = context.selection_end_offset();
    if context.editor.insert_string(offset, text).is_ok() {
        context.editor.move_caret_relatively(caret_shift);
    }
}

/// Whether the inserted text is the whole initializer of a `let` declaration.
fn is_let_initializer(context: &mut InsertionContext<'_>, text: &str) -> bool {
    let Some(offset) = context.tail_offset().checked_sub(TextSize::new(1)) else {
        return false;
    };
    if context.commit_document().is_err() {
        return false;
    }
    let Some(root) = context.db.rust_syntax(context.editor.file_id()) else {
        return false;
    };
    root.token_at_offset(offset)
        .right_biased()
        .and_then(|token| token.parent_ancestors().find_map(RsLetDecl::cast))
        .and_then(|let_decl| let_decl.expr())
        .is_some_and(|expr| expr.syntax().text() == text)
}

/// The innermost node of `kind` that starts at `start`.
fn find_element_at(root: &SyntaxNode, start: TextSize, kind: RawSyntaxKind) -> Option<SyntaxNode> {
    root.token_at_offset(start)
        .right_biased()?
        .parent_ancestors()
        .find(|node| node.kind() == kind && node.text_range().start() == start)
}

/// Whether `element` is inside a function: one of its contexts, including the contexts of code
/// fragments, is a function. Items of a module do not belong to the function the module is
/// declared in.
fn is_inside_function(db: &RoverDb, element: &SyntaxElement) -> bool {
    let node = match element {
        SyntaxElement::Node(node) => Some(node.clone()),
        SyntaxElement::Token(token) => token.parent(),
    };
    let Some(node) = node else {
        return false;
    };
    iter::successors(Some(PsiNode::new(RsNode::from(node))), |it| it.context(db))
        .map(|context| context.kind())
        .find(|&kind| kind == SyntaxKind::FUNCTION || kind == SyntaxKind::MOD_ITEM)
        == Some(SyntaxKind::FUNCTION)
}

/// Whether the element is a part of a macro call or of a macro expansion.
fn is_in_macro_call(db: &RoverDb, element: &SyntaxElement) -> bool {
    let node = match element {
        SyntaxElement::Node(node) => Some(node.clone()),
        SyntaxElement::Token(token) => token.parent(),
    };
    node.is_some_and(|node| {
        PsiNode::new(RsNode::from(node))
            .contexts(db)
            .any(|context| context.kind() == SyntaxKind::MACRO_CALL)
    })
}

/// The type of the trait reference of the `impl` before `element` (skipping whitespace).
fn impl_trait_path_type(element: &SyntaxElement) -> Option<RsPathType> {
    let impl_ = element
        .siblings_with_tokens(Direction::Prev)
        .skip(1)
        .find(|sibling| sibling.kind() != SyntaxKind::WHITE_SPACE.raw())?
        .into_node()
        .and_then(RsImplItem::cast)?;
    let last = iter::successors(impl_.syntax().last_child_or_token(), |child| {
        child.prev_sibling_or_token()
    })
    .find(|child| child.kind() != SyntaxKind::ERROR.raw())?;
    RsPathType::cast(last.into_node()?)
}

/// `pattern` requiring that the last child not matched by `skip` matches `child`, IntelliJ's
/// `withLastChildSkipping`.
fn with_last_child_skipping(
    pattern: PsiPattern,
    skip: PsiPattern,
    child: PsiPattern,
) -> PsiPattern {
    pattern.with_context("withLastChildSkipping", move |element, context| {
        let Some(node) = element.as_node() else {
            return false;
        };
        iter::successors(
            node.last_child_or_token(),
            SyntaxElement::prev_sibling_or_token,
        )
        .find(|last| !skip.accepts_in(last, context))
        .is_some_and(|last| child.accepts_in(&last, context))
    })
}

/// `pattern` requiring that the first leaf before the element that is not whitespace, a comment,
/// an error or empty matches `leaf`, IntelliJ's `afterLeaf`.
fn after_leaf(pattern: PsiPattern, leaf: PsiPattern) -> PsiPattern {
    let skip = RsPsiPattern::whitespace()
        .or(psi_element().with_element_type_in(RS_COMMENTS))
        .or(RsPsiPattern::error())
        .or(psi_element().with_text(""));
    pattern.after_leaf_skipping(skip, leaf)
}
