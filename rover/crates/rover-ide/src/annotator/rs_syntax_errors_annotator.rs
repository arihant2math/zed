//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsSyntaxErrorsAnnotator.kt

use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_base::stdext::UtilsStrExt;
use rover_base::text::TextRange;
use rover_cargo::project::workspace::Edition;
use rover_core::lang_core::compiler_feature::CompilerFeature;
use rover_core::macros::MacroExpansionKind;
use rover_core::psi::element::{
    AnyRsElement, AnyRsItemElement, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsLabelReferenceOwner, AnyRsLooplikeExpr, AnyRsNamedElement,
    AnyRsTraitOrImpl, RsAbstractableExt, RsAbstractableOwner, RsBindingModeKind, RsConstantExt,
    RsElementExt, RsElementPsiElementExt, RsExprRsBinaryOpExt, RsForeignModItemExt, RsFunctionExt,
    RsGenericDeclarationExt, RsItemElementExt, RsLabelReferenceOwner, RsLambdaExprExt, RsMacroExt,
    RsNameIdentifierOwner, RsPatBindingExt, RsPatRangeExt, RsPolyboundExt, RsPossibleMacroCallExt,
    RsReferenceElement, RsStructItemExt, RsStructKind, RsTypeAliasExt, RsTypeParamBoundsExt,
    RsTypeParameterExt, RsUnsafetyOwner, RsVisibilityOwner,
};
use rover_core::types::consts::const_::BinaryOperator;
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::Mutability;
use rover_core::utils::rs_diagnostic::{
    FixDescriptor, IdeFix, RsDiagnostic, RsDiagnosticKind, Severity,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsAlias, RsBinaryExpr, RsBlockExpr, RsBreakExpr, RsConstParameter, RsConstant, RsContExpr,
    RsDefaultParameterValue, RsEnumItem, RsEnumVariant, RsExpr, RsExternAbi, RsExternCrateItem,
    RsForeignModItem, RsFunction, RsImplItem, RsLabelDecl, RsLambdaExpr, RsLetExpr, RsLifetime,
    RsLifetimeParameter, RsMacro, RsMacro2, RsMacroBinding, RsModDeclItem, RsModItem,
    RsNamedFieldDecl, RsPat, RsPatBinding, RsPatRange, RsPolybound, RsPostfixDecExpr,
    RsPostfixIncExpr, RsPrefixIncExpr, RsSelfParameter, RsStructItem, RsSuperStructs, RsTraitAlias,
    RsTraitItem, RsTraitType, RsTypeAlias, RsTypeArgumentList, RsTypeParamBounds, RsTypeParameter,
    RsTypeParameterList, RsTypeReference, RsValueParameter, RsValueParameterList, RsWhereClause,
    RsWherePred,
};
use rover_syntax::literal::{RsLitExprExt, RsLiteralKindKind};
use rover_syntax::names_validator::RsNamesValidator;
use rover_syntax::ptr::{NodeKey, SyntaxNodePtr};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use semver::Version;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::fixes::{
    AddFeatureAttributeFix, AddMutableFix, AddTypeFix, EscapeKeywordFix, MakePublicFix,
    RemoveElementFix, RemovePolyBoundFix, RemoveStructLiteralFieldFix, ReplaceIncDecOperatorFix,
    RsAddLabelFix, RsConvertBlockToLoopFix, SubstituteTextFix,
};
use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{AnnotationHolder, HighlightSeverity, ProblemHighlightType};

/// The Rust version deprecating `where` clauses of type aliases placed before `=`.
const DEPRECATED_WHERE_CLAUSE_LOCATION_VERSION: Version = Version::new(1, 61, 0);

/// Reports code accepted by the parser but rejected by the compiler: misplaced or missing
/// items parts (bodies, types, qualifiers), invalid parameters and patterns, misordered
/// generic parameters and arguments, misused labels and reserved keywords.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsSyntaxErrorsAnnotator;

impl AnnotatorBase for RsSyntaxErrorsAnnotator {
    const NAME: &'static str = "RsSyntaxErrorsAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        let node = match element {
            SyntaxElement::Node(node) => node,
            SyntaxElement::Token(token) => {
                check_reserved_keyword(db, holder, token);
                check_reserved_syntax(db, holder, token);
                return;
            }
        };
        let raw_kind = node.kind();
        let Some(kind) = SyntaxKind::from_raw(raw_kind) else {
            return;
        };
        let mut cx = Cx { db, holder, node };
        match kind {
            SyntaxKind::BREAK_EXPR => cast(node).map(|it| cx.check_break_expr(it)),
            SyntaxKind::CONT_EXPR => cast(node).map(|it: RsContExpr| {
                let psi = PsiNode::new(it.clone());
                cx.check_label_in_while_condition(psi.into());
                cx.check_label_pointing_to_block(it);
            }),
            SyntaxKind::EXTERN_ABI => cast(node).map(|it| cx.check_extern_abi(it)),
            _ if AnyRsItemElement::can_cast(raw_kind) => {
                cx.check_item();
                match kind {
                    SyntaxKind::FUNCTION => cast(node).map(|it| cx.check_function(it)),
                    SyntaxKind::STRUCT_ITEM => cast(node).map(|it| cx.check_struct_item(it)),
                    SyntaxKind::TYPE_ALIAS => cast(node).map(|it| cx.check_type_alias(it)),
                    SyntaxKind::IMPL_ITEM => cast(node).map(|it| cx.check_impl_item(it)),
                    SyntaxKind::CONSTANT => cast(node).map(|it| cx.check_constant(it)),
                    SyntaxKind::MOD_ITEM => cast(node)
                        .map(|it: RsModItem| cx.check_invalid_unsafe(it.unsafe_(), "Module")),
                    SyntaxKind::MOD_DECL_ITEM => cast(node)
                        .map(|it: RsModDeclItem| cx.check_invalid_unsafe(it.unsafe_(), "Module")),
                    SyntaxKind::FOREIGN_MOD_ITEM => {
                        cast(node).map(|it| cx.check_foreign_mod_item(it))
                    }
                    _ => None,
                }
            }
            SyntaxKind::MACRO => cast(node).map(|it| cx.check_macro(it)),
            SyntaxKind::MACRO_CALL => {
                cx.deny_default_keyword("Macro invocations");
                None
            }
            SyntaxKind::VALUE_PARAMETER_LIST => {
                cast(node).map(|it| cx.check_value_parameter_list(it))
            }
            SyntaxKind::VALUE_PARAMETER => cast(node).map(|it| cx.check_value_parameter(it)),
            SyntaxKind::TYPE_PARAMETER_LIST => {
                cast(node).map(|it| cx.check_type_parameter_list(it))
            }
            SyntaxKind::TYPE_PARAMETER => cast(node).map(|it| cx.check_type_parameter(it)),
            SyntaxKind::TYPE_ARGUMENT_LIST => cast(node).map(|it| cx.check_type_argument_list(it)),
            SyntaxKind::LET_EXPR => cast(node).map(|_: RsLetExpr| cx.check_let_expr()),
            _ if RsPat::can_cast(raw_kind) => cast(node).map(|it| cx.check_pat(it)),
            SyntaxKind::TRAIT_TYPE => cast(node).map(|it| cx.check_trait_type(it)),
            SyntaxKind::UNDERSCORE_EXPR => {
                cx.check_underscore_expr();
                None
            }
            SyntaxKind::WHERE_PRED => cast(node).map(|it| cx.check_where_pred(it)),
            SyntaxKind::LAMBDA_EXPR => cast(node).map(|it| cx.check_lambda_expr(it)),
            SyntaxKind::DEFAULT_PARAMETER_VALUE => {
                cast(node).map(|it| cx.check_default_parameter_value(it))
            }
            SyntaxKind::TYPE_PARAM_BOUNDS => cast(node).map(|it| cx.check_type_param_bounds(it)),
            SyntaxKind::SUPER_STRUCTS => cast(node).map(|it| cx.check_super_structs(it)),
            SyntaxKind::PREFIX_INC_EXPR
            | SyntaxKind::POSTFIX_INC_EXPR
            | SyntaxKind::POSTFIX_DEC_EXPR => {
                cx.check_inc_dec_op();
                None
            }
            _ => None,
        };
    }
}

fn cast<N: AstNode>(node: &SyntaxNode) -> Option<N> {
    N::cast(node.clone())
}

/// The context of the checks of one element.
struct Cx<'a> {
    db: &'a RoverDb,
    holder: &'a mut AnnotationHolder,
    node: &'a SyntaxNode,
}

impl Cx<'_> {
    fn check_type_parameter(&mut self, item: RsTypeParameter) {
        let relaxed_bounds = PsiNode::new(item.clone())
            .bounds(self.db)
            .iter()
            .filter(|bound| bound.has_q(self.db))
            .count();
        if relaxed_bounds > 1 {
            self.add_diagnostic(RsDiagnostic::new(
                item.syntax().node_key(),
                RsDiagnosticKind::MultipleRelaxedBoundsError,
            ));
        }
    }

    fn check_impl_item(&mut self, item: RsImplItem) {
        let Some(unsafe_) = item.unsafe_() else {
            return;
        };
        if item.trait_ref().is_some() {
            return;
        }
        let Some(type_reference) = item.type_reference() else {
            return;
        };
        let fixes = vec![FixDescriptor::RemoveElement {
            element: token_key(&unsafe_),
            removing_element_name: format!("`{}`", unsafe_.text()),
        }];
        self.add_diagnostic(RsDiagnostic::new(
            type_reference.syntax().node_key(),
            RsDiagnosticKind::UnsafeInherentImplError { fixes },
        ));
    }

    fn check_break_expr(&mut self, item: RsBreakExpr) {
        let psi = PsiNode::new(item.clone());
        self.check_label_in_while_condition(psi.into());
        if item.expr().is_none() {
            return;
        }
        let loop_kind = match item.label() {
            Some(label) => {
                // E0426 is reported if the definition of the label is not found.
                let Some(label_decl) = PsiNode::new(label)
                    .reference(self.db)
                    .and_then(|reference| reference.resolve(self.db))
                else {
                    return;
                };
                label_decl.parent(self.db).map(|it| it.kind())
            }
            None => self
                .node
                .ancestors()
                .skip(1)
                .find(|it| {
                    matches!(
                        SyntaxKind::from_raw(it.kind()),
                        Some(SyntaxKind::FOR_EXPR | SyntaxKind::WHILE_EXPR | SyntaxKind::LOOP_EXPR)
                    ) || AnyRsItemElement::can_cast(it.kind())
                })
                .and_then(|it| SyntaxKind::from_raw(it.kind())),
        };
        let kind = match loop_kind {
            Some(SyntaxKind::FOR_EXPR) => "for",
            Some(SyntaxKind::WHILE_EXPR) => "while",
            _ => return,
        };
        self.add_diagnostic(RsDiagnostic::new(
            self.node.node_key(),
            RsDiagnosticKind::BreakExprInNonLoopError { kind: kind.into() },
        ));
    }

    fn check_label_in_while_condition(&mut self, item: AnyRsLabelReferenceOwner) {
        if item.label(self.db).is_some() {
            return;
        }
        let mut condition = None;
        for ancestor in self.node.ancestors().skip(1) {
            if ancestor.kind() == SyntaxKind::CONDITION.raw() {
                condition = Some(ancestor);
                break;
            }
            if AnyRsLooplikeExpr::can_cast(ancestor.kind())
                || AnyRsItemElement::can_cast(ancestor.kind())
            {
                return;
            }
        }
        let Some(condition) = condition else {
            return;
        };
        if condition
            .parent()
            .is_some_and(|it| it.kind() == SyntaxKind::WHILE_EXPR.raw())
        {
            let fixes = if self.holder.is_batch_mode() {
                Vec::new()
            } else {
                vec![ide_fix(RsAddLabelFix::new(item.clone()))]
            };
            self.add_diagnostic(RsDiagnostic::new(
                self.node.node_key(),
                RsDiagnosticKind::BreakContinueInWhileConditionWithoutLoopError {
                    element: item.psi(),
                    kind: self.node.text().into(),
                    fixes,
                },
            ));
        }
    }

    fn check_label_pointing_to_block(&mut self, cont_expr: RsContExpr) {
        let blocks: Vec<PsiNode<RsBlockExpr>> = cont_expr
            .label()
            .and_then(|label| PsiNode::new(label).reference(self.db))
            .map(|reference| reference.multi_resolve(self.db))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|it| it.parent(self.db)?.cast::<RsBlockExpr>())
            .collect();
        if blocks.is_empty() {
            return;
        }
        let fixes = match blocks.as_slice() {
            [block] => vec![FixDescriptor::ConvertBlockToLoop {
                element: block.clone(),
            }],
            _ => Vec::new(),
        };
        self.add_diagnostic(RsDiagnostic::new(
            self.node.node_key(),
            RsDiagnosticKind::ContinueLabelTargetBlock {
                element: PsiNode::new(cont_expr),
                fixes,
            },
        ));
    }

    fn check_item(&mut self) {
        let Some(item) = AnyRsItemElement::from_psi_node(self.psi()) else {
            return;
        };
        let item_name = item.item_kind_name(self.db).pluralize().capitalized();
        let highlight = item.item_def_keyword(self.db).map(|it| it.text_range());
        self.check_item_or_macro(&item_name, highlight);
    }

    fn check_macro(&mut self, element: RsMacro) {
        let macro_rules = PsiNode::new(element).macro_rules(self.db);
        self.check_item_or_macro("Macros", Some(macro_rules.text_range()));
    }

    fn check_item_or_macro(&mut self, item_name: &str, highlight: Option<TextRange>) {
        let raw_kind = self.node.kind();
        let is_abstractable = AnyRsAbstractable::can_cast(raw_kind);
        if !is_abstractable {
            let parent = self.psi().context(self.db);
            let owner = match parent {
                Some(parent) if parent.kind() == SyntaxKind::MEMBERS => parent.context(self.db),
                parent => parent,
            };
            if let Some(owner) = owner.and_then(AnyRsItemElement::from_psi_node)
                && matches!(
                    owner.kind(),
                    SyntaxKind::FOREIGN_MOD_ITEM | SyntaxKind::TRAIT_ITEM | SyntaxKind::IMPL_ITEM
                )
                && let Some(range) = highlight
            {
                let message = RsBundle::message(
                    "inspection.message.are.not.allowed.inside",
                    &[&item_name, &owner.article(), &owner.item_kind_name(self.db)],
                );
                self.holder
                    .new_annotation(HighlightSeverity::Error, message)
                    .range(range)
                    .create();
            }
        }

        if !is_abstractable && !AnyRsTraitOrImpl::can_cast(raw_kind) {
            self.deny_default_keyword(item_name);
        }
    }

    fn deny_default_keyword(&mut self, item_name: &str) {
        deny(
            self.holder,
            support::token(self.node, SyntaxKind::DEFAULT.raw()),
            RsBundle::message(
                "inspection.message.cannot.have.default.qualifier11",
                &[&item_name],
            ),
        );
    }

    fn check_function(&mut self, function: RsFunction) {
        let db = self.db;
        let fn_ = PsiNode::new(function.clone());
        self.check_can_use_variadic(&fn_);
        if fn_.is_main(db) && !fn_.get_generic_parameters(db, true, true, true).is_empty() {
            let type_parameter_list = function
                .type_parameter_list()
                .map_or_else(|| self.node.clone(), |it| it.syntax().clone());
            let fixes = vec![FixDescriptor::RemoveElement {
                element: type_parameter_list.node_key(),
                removing_element_name: format!("`{}`", type_parameter_list.text()),
            }];
            self.add_diagnostic(RsDiagnostic::new(
                type_parameter_list.node_key(),
                RsDiagnosticKind::MainWithGenericsError { fixes },
            ));
        }
        let title = fn_.title(db);
        let last_child = self.node.last_child_or_token().map(|it| it.text_range());
        let foreign_mod = foreign_mod_of(db, &fn_);
        let holder = &mut *self.holder;
        let owner = fn_.owner(db);
        if !matches!(owner, RsAbstractableOwner::Foreign) {
            deny(
                holder,
                fn_.safe(db),
                RsBundle::message(
                    "inspection.message.items.outside.unsafe.extern.cannot.be.declared.safe",
                    &[],
                ),
            );
        }
        match owner {
            RsAbstractableOwner::Free => {
                require(
                    holder,
                    fn_.block(db).is_some(),
                    RsBundle::message("inspection.message.must.have.body2", &[&title]),
                    last_child,
                );
                deny(
                    holder,
                    fn_.default(db),
                    RsBundle::message(
                        "inspection.message.cannot.have.default.qualifier10",
                        &[&title],
                    ),
                );
            }
            RsAbstractableOwner::Trait(_) => {
                deny(
                    holder,
                    fn_.default(db),
                    RsBundle::message(
                        "inspection.message.cannot.have.default.qualifier9",
                        &[&title],
                    ),
                );
                deny(
                    holder,
                    fn_.vis(db),
                    RsBundle::message("inspection.message.cannot.have.pub.qualifier2", &[&title]),
                );
                if let Some(const_) = function.const_() {
                    self.add_diagnostic(RsDiagnostic::new(
                        token_key(&const_),
                        RsDiagnosticKind::ConstTraitFnError,
                    ));
                }
            }
            RsAbstractableOwner::Impl { .. } => {
                require(
                    holder,
                    fn_.block(db).is_some(),
                    RsBundle::message("inspection.message.must.have.body", &[&title]),
                    last_child,
                );
                if fn_.default(db).is_some() {
                    deny(
                        holder,
                        fn_.vis(db),
                        RsBundle::message(
                            "inspection.message.default.cannot.have.pub.qualifier",
                            &[&first_lower(&title)],
                        ),
                    );
                }
            }
            RsAbstractableOwner::Foreign => {
                deny(
                    holder,
                    fn_.default(db),
                    RsBundle::message(
                        "inspection.message.cannot.have.default.qualifier8",
                        &[&title],
                    ),
                );
                deny(
                    holder,
                    fn_.block(db),
                    RsBundle::message("inspection.message.cannot.have.body2", &[&title]),
                );
                deny(
                    holder,
                    function.const_(),
                    RsBundle::message("inspection.message.cannot.have.const.qualifier", &[&title]),
                );
                if let Some(foreign_mod) = foreign_mod.filter(|it| !it.is_unsafe(db)) {
                    deny_with(
                        holder,
                        function.unsafe_(),
                        RsBundle::message(
                            "inspection.message.cannot.have.unsafe.qualifier",
                            &[&title],
                        ),
                        None,
                        HighlightSeverity::Error,
                        add_unsafe_to_extern_block_fix(db, &foreign_mod),
                    );
                    deny_safety_qualifier_in_safe_extern_block(
                        db,
                        holder,
                        fn_.safe(db),
                        &foreign_mod,
                    );
                }
                deny(
                    holder,
                    function.extern_abi().map(|it| it.syntax().clone()),
                    RsBundle::message("inspection.message.cannot.have.extern.abi", &[&title]),
                );
            }
        }
    }

    fn check_struct_item(&mut self, item: RsStructItem) {
        if PsiNode::new(item.clone()).struct_kind(self.db) == RsStructKind::Union
            && let Some(tuple_fields) = item.tuple_fields()
        {
            deny(
                self.holder,
                Some(tuple_fields.syntax().clone()),
                RsBundle::message("inspection.message.union.cannot.be.tuple.like", &[]),
            );
        }
    }

    fn check_super_structs(&mut self, element: RsSuperStructs) {
        let highlight = combined_range(
            element
                .type_reference_list()
                .map(|it| Some(it.syntax().text_range())),
        );
        deny_with(
            self.holder,
            Some(self.node.clone()),
            RsBundle::message("error.message.struct.inheritance.is.not.supported", &[]),
            highlight,
            HighlightSeverity::Error,
            Some(Box::new(RemoveElementFix::new(
                self.node.clone().into(),
                "super structs".to_owned(),
            ))),
        );
    }

    fn check_type_alias(&mut self, ta: RsTypeAlias) {
        let db = self.db;
        let holder = &mut *self.holder;
        let psi = PsiNode::new(ta.clone());
        let name = ta
            .identifier()
            .map(|it| it.text().to_owned())
            .unwrap_or_default();
        let title = RsBundle::message("inspection.message.type.0", &[&name]);
        let ta_range = Some(self.node.text_range());

        let eq = ta.eq();
        let where_clauses: Vec<_> = ta.where_clause_list().collect();
        let start_of = |it: &&RsWhereClause| it.syntax().text_range().start();
        let where_clause_before_eq = eq.as_ref().and_then(|eq| {
            where_clauses
                .first()
                .filter(|it| start_of(it) < eq.text_range().start())
        });
        let where_clause_after_eq = eq.as_ref().and_then(|eq| {
            where_clauses
                .last()
                .filter(|it| start_of(it) > eq.text_range().start())
        });
        let type_param_bounds = ta.type_param_bounds().map(|it| it.syntax().clone());
        let type_reference = ta.type_reference().map(|it| it.syntax().clone());

        match psi.owner(db) {
            RsAbstractableOwner::Free => {
                deny(
                    holder,
                    psi.default(db),
                    RsBundle::message(
                        "inspection.message.cannot.have.default.qualifier7",
                        &[&title],
                    ),
                );
                deny(
                    holder,
                    type_param_bounds,
                    RsBundle::message("inspection.message.bounds.on.have.no.effect3", &[&title]),
                );
                require(
                    holder,
                    type_reference.is_some(),
                    RsBundle::message("inspection.message.should.have.body2", &[&title]),
                    ta_range,
                );
                deny(
                    holder,
                    where_clause_after_eq.map(|it| it.syntax().clone()),
                    RsBundle::message(
                        "inspection.message.cannot.have.where.clause.after.type",
                        &[&title],
                    ),
                );
            }
            RsAbstractableOwner::Trait(_) => {
                deny(
                    holder,
                    psi.default(db),
                    RsBundle::message(
                        "inspection.message.cannot.have.default.qualifier6",
                        &[&title],
                    ),
                );
            }
            RsAbstractableOwner::Impl { is_inherent, .. } => {
                if is_inherent {
                    deny(
                        holder,
                        psi.default(db),
                        RsBundle::message(
                            "inspection.message.cannot.have.default.qualifier5",
                            &[&title],
                        ),
                    );
                }
                deny(
                    holder,
                    type_param_bounds,
                    RsBundle::message("inspection.message.bounds.on.have.no.effect2", &[&title]),
                );
                require(
                    holder,
                    type_reference.is_some(),
                    RsBundle::message("inspection.message.should.have.body", &[&title]),
                    ta_range,
                );

                let Some(version) = psi
                    .cargo_project(db)
                    .and_then(|project| project.rustc_info()?.version.clone())
                else {
                    return;
                };
                if version.semver < DEPRECATED_WHERE_CLAUSE_LOCATION_VERSION {
                    return;
                }
                deny_with(
                    holder,
                    where_clause_before_eq.map(|it| it.syntax().clone()),
                    RsBundle::message(
                        "inspection.message.cannot.have.where.clause.before.type",
                        &[&title],
                    ),
                    None,
                    HighlightSeverity::WeakWarning,
                    None,
                );
            }
            RsAbstractableOwner::Foreign => {
                deny(
                    holder,
                    psi.default(db),
                    RsBundle::message(
                        "inspection.message.cannot.have.default.qualifier4",
                        &[&title],
                    ),
                );
                deny(
                    holder,
                    ta.type_parameter_list().map(|it| it.syntax().clone()),
                    RsBundle::message(
                        "inspection.message.cannot.have.generic.parameters",
                        &[&title],
                    ),
                );
                deny(
                    holder,
                    where_clauses.first().map(|it| it.syntax().clone()),
                    RsBundle::message("inspection.message.cannot.have.where.clause", &[&title]),
                );
                deny(
                    holder,
                    type_param_bounds,
                    RsBundle::message("inspection.message.bounds.on.have.no.effect", &[&title]),
                );
                deny_with(
                    holder,
                    type_reference,
                    RsBundle::message("inspection.message.cannot.have.body", &[&title]),
                    ta_range,
                    HighlightSeverity::Error,
                    None,
                );
            }
        }
    }

    fn check_constant(&mut self, constant: RsConstant) {
        let db = self.db;
        let holder = &mut *self.holder;
        let psi = PsiNode::new(constant.clone());
        let name = psi.name_like_element(db).text().to_owned();
        let title = if constant.static_().is_some() {
            RsBundle::message("inspection.message.static.constant", &[&name])
        } else {
            RsBundle::message("inspection.message.constant", &[&name])
        };
        let constant_range = Some(self.node.text_range());
        let expr = constant.expr().map(|it| it.syntax().clone());
        let owner = psi.owner(db);
        if !matches!(owner, RsAbstractableOwner::Foreign) {
            deny(
                holder,
                psi.safe(db),
                RsBundle::message(
                    "inspection.message.items.outside.unsafe.extern.cannot.be.declared.safe",
                    &[],
                ),
            );
            deny(
                holder,
                psi.unsafe_(db),
                RsBundle::message(
                    "inspection.message.static.items.cannot.be.declared.unsafe.outside.extern.block",
                    &[],
                ),
            );
        }
        match owner {
            RsAbstractableOwner::Free => {
                deny(
                    holder,
                    psi.default(db),
                    RsBundle::message(
                        "inspection.message.cannot.have.default.qualifier3",
                        &[&title],
                    ),
                );
                require(
                    holder,
                    expr.is_some(),
                    RsBundle::message("inspection.message.must.have.value2", &[&title]),
                    constant_range,
                );
            }
            RsAbstractableOwner::Foreign => {
                deny(
                    holder,
                    psi.default(db),
                    RsBundle::message(
                        "inspection.message.cannot.have.default.qualifier2",
                        &[&title],
                    ),
                );
                if let Some(foreign_mod) = foreign_mod_of(db, &psi).filter(|it| !it.is_unsafe(db)) {
                    for qualifier in [psi.safe(db), psi.unsafe_(db)] {
                        deny_safety_qualifier_in_safe_extern_block(
                            db,
                            holder,
                            qualifier,
                            &foreign_mod,
                        );
                    }
                }
                require(
                    holder,
                    constant.static_().is_some(),
                    RsBundle::message(
                        "inspection.message.only.static.constants.are.allowed.in.extern.blocks",
                        &[],
                    ),
                    constant.const_().map(|it| it.text_range()),
                );
                let highlight = combined_range([
                    constant.eq().map(|it| it.text_range()),
                    expr.as_ref().map(|it| it.text_range()),
                ]);
                deny_with(
                    holder,
                    expr,
                    RsBundle::message(
                        "inspection.message.static.constants.in.extern.blocks.cannot.have.values",
                        &[],
                    ),
                    highlight,
                    HighlightSeverity::Error,
                    None,
                );
            }
            RsAbstractableOwner::Trait(_) => {
                deny(
                    holder,
                    psi.vis(db),
                    RsBundle::message("inspection.message.cannot.have.pub.qualifier", &[&title]),
                );
                deny(
                    holder,
                    psi.default(db),
                    RsBundle::message(
                        "inspection.message.cannot.have.default.qualifier",
                        &[&title],
                    ),
                );
                deny(
                    holder,
                    constant.static_(),
                    RsBundle::message(
                        "inspection.message.static.constants.are.not.allowed.in.traits",
                        &[],
                    ),
                );
            }
            RsAbstractableOwner::Impl { .. } => {
                deny(
                    holder,
                    constant.static_(),
                    RsBundle::message(
                        "inspection.message.static.constants.are.not.allowed.in.impl.blocks",
                        &[],
                    ),
                );
                require(
                    holder,
                    expr.is_some(),
                    RsBundle::message("inspection.message.must.have.value", &[&title]),
                    constant_range,
                );
            }
        }
        check_constant_type(db, holder, &psi, &constant);
    }

    fn check_value_parameter_list(&mut self, params: RsValueParameterList) {
        let Some(function) = self.node.parent().and_then(|it| cast::<RsFunction>(&it)) else {
            return;
        };
        let db = self.db;
        let holder = &mut *self.holder;
        let fn_ = PsiNode::new(function);
        let title = fn_.title(db);
        let self_parameter = params.self_parameter().map(|it| it.syntax().clone());
        let dot3 = params.variadic().and_then(|it| it.dotdotdot());
        match fn_.owner(db) {
            RsAbstractableOwner::Free => {
                deny(
                    holder,
                    self_parameter,
                    RsBundle::message("inspection.message.cannot.have.self.parameter2", &[&title]),
                );
                check_variadic(db, holder, &fn_, &title, dot3);
            }
            RsAbstractableOwner::Trait(_) | RsAbstractableOwner::Impl { .. } => {
                deny(
                    holder,
                    dot3,
                    RsBundle::message("inspection.message.cannot.be.variadic2", &[&title]),
                );
            }
            RsAbstractableOwner::Foreign => {
                deny(
                    holder,
                    self_parameter,
                    RsBundle::message("inspection.message.cannot.have.self.parameter", &[&title]),
                );
                check_dot3_parameter(holder, dot3);
            }
        }
    }

    fn check_pat(&mut self, pat: RsPat) {
        if let RsPat::PatRange(range) = &pat {
            self.check_pat_range(range);
        }
        self.check_general_pat(pat);
    }

    fn check_general_pat(&mut self, pat: RsPat) {
        let Some(value_parameter) = self
            .node
            .parent()
            .filter(|it| it.kind() == SyntaxKind::VALUE_PARAMETER.raw())
        else {
            return;
        };
        let Some(owner) = value_parameter.parent().and_then(|it| it.parent()) else {
            return;
        };
        if let Some(function) = cast::<RsFunction>(&owner) {
            let owner = PsiNode::new(function.clone()).owner(self.db);
            let diagnostic = match owner {
                RsAbstractableOwner::Foreign if is_complex_pattern(self.db, Some(&pat)) => {
                    RsDiagnosticKind::PatternArgumentInForeignFunctionError
                }
                RsAbstractableOwner::Trait(_)
                    if is_complex_pattern(self.db, Some(&pat))
                        && PsiNode::new(function).block(self.db).is_none() =>
                {
                    RsDiagnosticKind::PatternArgumentInFunctionWithoutBodyError
                }
                _ => return,
            };
            self.add_diagnostic(RsDiagnostic::new(self.node.node_key(), diagnostic));
        } else if owner.kind() == SyntaxKind::FN_POINTER_TYPE.raw()
            && (is_complex_pattern(self.db, Some(&pat)) || matches!(pat, RsPat::PatMacro(_)))
        {
            self.add_diagnostic(RsDiagnostic::new(
                self.node.node_key(),
                RsDiagnosticKind::PatternArgumentInFunctionPointerTypeError,
            ));
        }
    }

    fn check_value_parameter(&mut self, param: RsValueParameter) {
        let Some(function) = self
            .node
            .parent()
            .and_then(|it| it.parent())
            .and_then(|it| cast::<RsFunction>(&it))
        else {
            return;
        };
        let db = self.db;
        let fn_ = PsiNode::new(function);
        let has_pat = param.pat().is_some();
        let param_range = Some(self.node.text_range());
        match fn_.owner(db) {
            RsAbstractableOwner::Free | RsAbstractableOwner::Impl { .. } => require(
                self.holder,
                has_pat,
                RsBundle::message(
                    "inspection.message.cannot.have.anonymous.parameters2",
                    &[&fn_.title(db)],
                ),
                param_range,
            ),
            RsAbstractableOwner::Foreign => require(
                self.holder,
                has_pat,
                RsBundle::message(
                    "inspection.message.cannot.have.anonymous.parameters",
                    &[&fn_.title(db)],
                ),
                param_range,
            ),
            RsAbstractableOwner::Trait(_) => {
                if has_pat {
                    return;
                }
                let message = RsBundle::message(
                    "inspection.message.anonymous.functions.parameters.are.deprecated.rfc",
                    &[],
                );
                let range = self.node.text_range();
                let fix = PsiNode::new(param).containing_file(db).and_then(|file| {
                    SubstituteTextFix::replace(
                        db,
                        RsBundle::message("intention.name.add.dummy.parameter.name", &[]),
                        &file,
                        range,
                        format!("_: {}", self.node.text()),
                    )
                });
                let mut builder = self
                    .holder
                    .new_annotation(HighlightSeverity::Warning, message)
                    .range(range);
                if let Some(fix) = fix {
                    builder = builder.with_fix(Box::new(fix));
                }
                builder.create();
            }
        }
    }

    fn check_default_parameter_value(&mut self, default: RsDefaultParameterValue) {
        deny_with(
            self.holder,
            default.expr().map(|it| it.syntax().clone()),
            RsBundle::message(
                "inspection.message.default.parameter.values.are.not.supported.in.rust",
                &[],
            ),
            None,
            HighlightSeverity::Error,
            Some(Box::new(RemoveElementFix::new(
                self.node.clone().into(),
                "default parameter value".to_owned(),
            ))),
        );
    }

    fn check_type_param_bounds(&mut self, bounds: RsTypeParamBounds) {
        if let Some(impl_) = bounds.impl_() {
            let fix = RemoveElementFix::new(impl_.clone().into(), "`impl` keyword".to_owned());
            deny_with(
                self.holder,
                Some(impl_),
                RsBundle::message(
                    "inspection.message.expected.trait.bound.found.impl.trait.type",
                    &[],
                ),
                None,
                HighlightSeverity::Error,
                Some(Box::new(fix)),
            );
        }

        if let Some(dyn_) = PsiNode::new(bounds).dyn_(self.db) {
            let fix = RemoveElementFix::new(dyn_.clone().into(), "`dyn` keyword".to_owned());
            deny_with(
                self.holder,
                Some(dyn_),
                RsBundle::message("inspection.message.invalid.dyn.keyword", &[]),
                None,
                HighlightSeverity::Error,
                Some(Box::new(fix)),
            );
        }
    }

    fn check_type_parameter_list(&mut self, list: RsTypeParameterList) {
        let parent = self.node.parent();
        let parent_kind = parent.as_ref().map(|it| it.kind());
        if parent_kind == Some(SyntaxKind::IMPL_ITEM.raw())
            || parent_kind == Some(SyntaxKind::FUNCTION.raw())
        {
            if let Some(function) = parent.as_ref().and_then(cast::<RsFunction>)
                && PsiNode::new(function).owner(self.db) == RsAbstractableOwner::Foreign
            {
                let generics_count = list.type_parameter_list().count();
                let const_count = list.const_parameter_list().count();
                if generics_count > 0 || const_count > 0 {
                    let kinds = if const_count == 0 {
                        "type"
                    } else if generics_count == 0 {
                        "const"
                    } else {
                        "type or const"
                    };
                    self.add_diagnostic(RsDiagnostic::new(
                        self.node.node_key(),
                        RsDiagnosticKind::ConstOrTypeParamsInExternError {
                            kinds: kinds.into(),
                        },
                    ));
                }
            }

            for type_reference in list
                .type_parameter_list()
                .filter_map(|it| it.type_reference())
            {
                self.holder
                    .new_annotation(
                        HighlightSeverity::Error,
                        RsBundle::message(
                            "inspection.message.defaults.for.type.parameters.are.only.allowed.in.struct.enum.type.or.trait.definitions",
                            &[],
                        ),
                    )
                    .range(type_reference.syntax().text_range())
                    .create();
            }
        } else {
            let type_parameters: Vec<_> = list.type_parameter_list().collect();
            let last_not_default_index = type_parameters
                .iter()
                .rposition(|it| it.type_reference().is_none())
                .unwrap_or(0);
            for type_parameter in &type_parameters[..last_not_default_index] {
                if type_parameter.type_reference().is_none() {
                    continue;
                }
                self.holder
                    .new_annotation(
                        HighlightSeverity::Error,
                        RsBundle::message(
                            "inspection.message.type.parameters.with.default.must.be.trailing",
                            &[],
                        ),
                    )
                    .range(type_parameter.syntax().text_range())
                    .create();
            }
        }

        check_type_list(self.holder, self.node, "parameters");
    }

    fn check_type_argument_list(&mut self, args: RsTypeArgumentList) {
        check_type_list(self.holder, self.node, "arguments");

        let Some(start_of_assoc_type_bindings) = args
            .assoc_type_binding_list()
            .next()
            .map(|it| it.syntax().text_range().start())
        else {
            return;
        };
        let generics = args
            .lifetime_list()
            .map(|it| it.syntax().clone())
            .chain(args.type_reference_list().map(|it| it.syntax().clone()))
            .chain(args.expr_list().map(|it| it.syntax().clone()));
        for generic in generics {
            if generic.text_range().start() > start_of_assoc_type_bindings {
                self.holder
                    .new_annotation(
                        HighlightSeverity::Error,
                        RsBundle::message(
                            "inspection.message.generic.arguments.must.come.before.first.constraint",
                            &[],
                        ),
                    )
                    .range(generic.text_range())
                    .create();
            }
        }
    }

    fn check_extern_abi(&mut self, element: RsExternAbi) {
        let Some(lit_expr) = element.lit_expr() else {
            return;
        };
        let Some(literal_kind) = lit_expr.kind() else {
            return;
        };
        if !matches!(literal_kind.kind, RsLiteralKindKind::String { .. }) {
            self.holder
                .new_annotation(
                    HighlightSeverity::Error,
                    RsBundle::message("inspection.message.non.string.abi.literal", &[]),
                )
                .range(lit_expr.syntax().text_range())
                .create();
        }
    }

    fn check_foreign_mod_item(&mut self, item: RsForeignModItem) {
        let db = self.db;
        let foreign_mod = PsiNode::new(item.clone());
        if foreign_mod.is_unsafe(db) || !foreign_mod.is_at_least_edition_2024(db) {
            return;
        }
        let Some(abi) = item.extern_abi() else {
            return;
        };
        deny_with(
            self.holder,
            Some(abi.syntax().clone()),
            RsBundle::message("inspection.message.extern.blocks.must.be.unsafe", &[]),
            None,
            HighlightSeverity::Error,
            add_unsafe_to_extern_block_fix(db, &foreign_mod),
        );
    }

    fn check_invalid_unsafe(&mut self, unsafe_: Option<SyntaxToken>, item_name: &str) {
        if let Some(unsafe_) = unsafe_ {
            self.holder
                .new_annotation(
                    HighlightSeverity::Error,
                    RsBundle::message(
                        "inspection.message.cannot.be.declared.unsafe",
                        &[&item_name],
                    ),
                )
                .range(unsafe_.text_range())
                .create();
        }
    }

    fn check_let_expr(&mut self) {
        let mut ancestor = self.node.parent();
        while let Some(node) = ancestor {
            match SyntaxKind::from_raw(node.kind()) {
                Some(SyntaxKind::CONDITION | SyntaxKind::MATCH_ARM_GUARD) => return,
                Some(SyntaxKind::BINARY_EXPR)
                    if cast::<RsBinaryExpr>(&node)
                        .and_then(|it| it.binary_op())
                        .is_some_and(|it| it.andand().is_some()) =>
                {
                    ancestor = node.parent();
                }
                _ => break,
            }
        }
        deny(
            self.holder,
            Some(self.node.clone()),
            RsBundle::message(
                "inspection.message.let.expressions.are.not.supported.here",
                &[],
            ),
        );
    }

    fn check_pat_range(&mut self, element: &RsPatRange) {
        let psi = PsiNode::new(element.clone());
        let start = psi.start(self.db);
        let end = psi.end(self.db);
        let holder = &mut *self.holder;
        if let Some(dotdot) = element.dotdot() {
            if start.is_none() && end.is_none() {
                deny(
                    holder,
                    Some(dotdot),
                    RsBundle::message("inspection.message.unexpected3", &[]),
                );
            }
        } else if let Some(dotdoteq) = element.dotdoteq() {
            if start.is_none() && end.is_none() {
                deny(
                    holder,
                    Some(dotdoteq),
                    RsBundle::message("inspection.message.unexpected2", &[]),
                );
            }
        } else if let Some(dotdotdot) = element.dotdotdot() {
            if start.is_none() && end.is_none() {
                deny(
                    holder,
                    Some(dotdotdot),
                    RsBundle::message("inspection.message.unexpected", &[]),
                );
            } else if start.is_none() {
                deny(
                    holder,
                    Some(dotdotdot),
                    RsBundle::message(
                        "inspection.message.range.to.patterns.with.are.not.allowed",
                        &[],
                    ),
                );
            }
        }
    }

    fn check_trait_type(&mut self, element: RsTraitType) {
        if element.impl_().is_some() {
            return;
        }
        let bounds: Vec<_> = element.polybound_list().collect();
        let is_lifetime_bound =
            |bound: &RsPolybound| bound.bound().and_then(|it| it.lifetime()).is_some();

        let lifetime_bounds: Vec<_> = bounds.iter().filter(|it| is_lifetime_bound(it)).collect();
        if lifetime_bounds.len() > 1 {
            let fixes = lifetime_bounds
                .into_iter()
                .map(|it| {
                    ide_fix(RemovePolyBoundFix::with_bound_text(
                        self.db,
                        PsiNode::new(it.clone()),
                    ))
                })
                .collect();
            self.add_diagnostic(RsDiagnostic::new(
                self.node.node_key(),
                RsDiagnosticKind::TooManyLifetimeBoundsOnTraitObjectError { fixes },
            ));
        }

        if bounds.iter().all(is_lifetime_bound) {
            self.add_diagnostic(RsDiagnostic::new(
                self.node.node_key(),
                RsDiagnosticKind::AtLeastOneTraitForObjectTypeError,
            ));
        }
    }

    fn check_underscore_expr(&mut self) {
        if !self.is_underscore_allowed() {
            deny(
                self.holder,
                Some(self.node.clone()),
                RsBundle::message(
                    "inspection.message.in.expressions.can.only.be.used.on.left.hand.side.assignment",
                    &[],
                ),
            );
        }
    }

    fn is_underscore_allowed(&self) -> bool {
        let Some(binary_expr) = self
            .node
            .ancestors()
            .skip(1)
            .find_map(|it| cast::<RsBinaryExpr>(&it))
        else {
            return false;
        };
        let is_assignment = binary_expr.binary_op().is_some_and(|op| {
            matches!(
                PsiNode::new(op).operator_type(self.db),
                BinaryOperator::Assignment(_)
            )
        });
        if !is_assignment {
            return false;
        }
        binary_expr
            .left()
            .is_some_and(|left| self.node.ancestors().any(|it| it == *left.syntax()))
    }

    fn check_where_pred(&mut self, bound_pred: RsWherePred) {
        let has_for_lifetimes = bound_pred
            .for_lifetimes()
            .is_some_and(|it| it.lifetime_parameter_list().next().is_some());
        if !has_for_lifetimes {
            return;
        }
        let bounds = bound_pred
            .type_param_bounds()
            .into_iter()
            .flat_map(|it| it.polybound_list());
        for bound in bounds {
            let has_nested_for_lifetimes = bound
                .for_lifetimes()
                .is_some_and(|it| it.lifetime_parameter_list().next().is_some());
            if has_nested_for_lifetimes {
                let psi = PsiNode::new(bound.clone());
                let fixes = vec![ide_fix(RemovePolyBoundFix::with_bound_text(
                    self.db,
                    psi.clone(),
                ))];
                self.add_diagnostic(RsDiagnostic::new(
                    bound.syntax().node_key(),
                    RsDiagnosticKind::NestedQuantificationOfLifetimeBoundsError {
                        element: psi,
                        fixes,
                    },
                ));
            }
        }
    }

    fn check_lambda_expr(&mut self, lambda: RsLambdaExpr) {
        let Some(async_) = PsiNode::new(lambda.clone()).async_(self.db) else {
            return;
        };
        if lambda.move_().is_some() {
            return;
        }
        let Some(value_parameter_list) = lambda.value_parameter_list() else {
            return;
        };
        if value_parameter_list.value_parameter_list().next().is_some() {
            self.add_diagnostic(RsDiagnostic::async_non_move_closure_with_parameters(
                token_key(&async_),
                PsiNode::new(value_parameter_list),
            ));
        }
    }

    fn check_inc_dec_op(&mut self) {
        let operator = if let Some(expr) = cast::<RsPrefixIncExpr>(self.node) {
            expr.inc().map(|it| it.syntax().clone())
        } else if let Some(expr) = cast::<RsPostfixIncExpr>(self.node) {
            expr.inc().map(|it| it.syntax().clone())
        } else if let Some(expr) = cast::<RsPostfixDecExpr>(self.node) {
            expr.dec().map(|it| it.syntax().clone())
        } else {
            None
        };
        let Some(operator) = operator else {
            return;
        };
        let Some(element) =
            AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(operator.clone())))
        else {
            return;
        };
        self.add_diagnostic(RsDiagnostic::new(
            operator.node_key(),
            RsDiagnosticKind::RustHasNoIncDecOperator { element },
        ));
    }

    fn check_can_use_variadic(&mut self, function: &PsiNode<RsFunction>) {
        if function.is_variadic(self.db)
            && function.owner(self.db) == RsAbstractableOwner::Foreign
            && !function.is_c_or_cdecl_abi(self.db)
        {
            self.add_diagnostic(RsDiagnostic::new(
                function.node_key(),
                RsDiagnosticKind::VariadicParametersUsedOnNonCABIError,
            ));
        }
    }

    fn psi(&self) -> PsiNode<RsNode> {
        PsiNode::new(RsNode::from(self.node.clone()))
    }

    fn add_diagnostic(&mut self, diagnostic: RsDiagnostic) {
        add_diagnostic(self.db, self.holder, self.node, &diagnostic);
    }
}

fn check_constant_type(
    db: &RoverDb,
    holder: &mut AnnotationHolder,
    psi: &PsiNode<RsConstant>,
    constant: &RsConstant,
) {
    if constant.colon().is_some() || constant.type_reference().is_some() {
        return;
    }
    let name_element = psi.name_like_element(db);
    let type_text = if psi.is_const(db) { "const" } else { "static" };
    let message = RsBundle::message("inspection.message.missing.type.for.item", &[&type_text]);
    let mut builder = holder
        .new_annotation(HighlightSeverity::Error, message)
        .range(name_element.text_range());
    if let Some(expr) = constant.expr() {
        let ty = PsiNode::new(expr).type_(db);
        builder = builder.with_fix(Box::new(AddTypeFix::new(db, name_element.into(), &ty)));
    }
    builder.create();
}

fn check_variadic(
    db: &RoverDb,
    holder: &mut AnnotationHolder,
    function: &PsiNode<RsFunction>,
    title: &str,
    dot3: Option<SyntaxToken>,
) {
    let Some(dot3) = dot3 else {
        return;
    };
    if function.is_unsafe(db) && function.actual_abi_name(db) == "C" {
        let context = dot3.parent();
        let diagnostic = CompilerFeature::c_variadic().check(
            db,
            &dot3.into(),
            "C-variadic functions",
            Vec::new(),
            Vec::new(),
        );
        if let (Some(diagnostic), Some(context)) = (diagnostic, context) {
            add_diagnostic(db, holder, &context, &diagnostic);
        }
    } else {
        deny(
            holder,
            Some(dot3),
            RsBundle::message("inspection.message.cannot.be.variadic", &[&title]),
        );
    }
}

fn check_dot3_parameter(holder: &mut AnnotationHolder, dot3: Option<SyntaxToken>) {
    let Some(dot3) = dot3 else {
        return;
    };
    let Some(leaf) = right_visible_leaves(&dot3).next() else {
        return;
    };
    if leaf.text() != ")" {
        holder
            .new_annotation(
                HighlightSeverity::Error,
                RsBundle::message(
                    "inspection.message.must.be.last.in.argument.list.for.variadic.function",
                    &[],
                ),
            )
            .range(leaf.text_range())
            .create();
    }
}

fn is_complex_pattern(db: &RoverDb, pat: Option<&RsPat>) -> bool {
    match pat {
        None | Some(RsPat::PatWild(_)) => false,
        Some(RsPat::PatIdent(pat)) => {
            let is_complex_binding = pat.pat_binding().is_some_and(|binding| {
                let binding = PsiNode::new(binding);
                binding.mutability(db) == Mutability::Mutable
                    || matches!(
                        binding.binding_kind(db),
                        RsBindingModeKind::BindByReference(_)
                    )
            });
            is_complex_binding || pat.at().is_some()
        }
        Some(RsPat::PatMacro(pat)) => pat
            .macro_call()
            .and_then(|call| PsiNode::new(call).expansion(db))
            .is_some_and(|expansion| match expansion.kind {
                MacroExpansionKind::Pat { pat } => {
                    is_complex_pattern(db, pat.try_syntax_node(db).as_ref())
                }
                _ => false,
            }),
        Some(_) => true,
    }
}

fn check_type_list(holder: &mut AnnotationHolder, type_list: &SyntaxNode, elements_name: &str) {
    let mut kind = TypeKind::Lifetime;
    for child in type_list.children() {
        let Some(new_kind) = TypeKind::for_type(&child) else {
            continue;
        };
        if new_kind.can_stand_after(kind) {
            kind = new_kind;
        } else {
            let new_state_name = new_kind.presentable_name().capitalized();
            holder
                .new_annotation(
                    HighlightSeverity::Error,
                    RsBundle::message(
                        "inspection.message.must.be.declared.prior.to",
                        &[
                            &new_state_name,
                            &elements_name,
                            &kind.presentable_name(),
                            &elements_name,
                        ],
                    ),
                )
                .range(child.text_range())
                .create();
        }
    }
}

fn check_reserved_keyword(db: &RoverDb, holder: &mut AnnotationHolder, item: &SyntaxToken) {
    if item.kind() != SyntaxKind::IDENTIFIER.raw()
        || !RsNamesValidator::RESERVED_KEYWORDS.contains(&item.text())
    {
        return;
    }
    // Reserved keywords can be used as tokens of macro calls and macro definitions.
    let is_macro_related = item.parent_ancestors().any(|it| {
        matches!(
            SyntaxKind::from_raw(it.kind()),
            Some(
                SyntaxKind::MACRO_ARGUMENT
                    | SyntaxKind::MACRO_EXPANSION_CONTENTS
                    | SyntaxKind::MACRO_PATTERN_CONTENTS
                    | SyntaxKind::META_ITEM_ARGS
                    | SyntaxKind::COMPACT_TT
            )
        )
    });
    if is_macro_related {
        return;
    }

    let Some(parent) = item.parent() else {
        return;
    };
    let mut fixes = Vec::new();
    if name_identifier(db, &PsiNode::new(RsNode::from(parent.clone()))).as_ref() == Some(item) {
        fixes.push(ide_fix(EscapeKeywordFix::new(item.clone().into(), false)));
    }
    add_diagnostic(
        db,
        holder,
        &parent,
        &RsDiagnostic::new(
            token_key(item),
            RsDiagnosticKind::ReservedIdentifierIsUsed { fixes },
        ),
    );
}

/// Reports token sequences that the lexer of rustc rejects depending on the edition: identifiers
/// directly followed by `#` or a string literal (reserved prefixes, since edition 2021),
/// `#"..."#` (guarded string literals) and `##` (multi-hash tokens), since edition 2024.
fn check_reserved_syntax(db: &RoverDb, holder: &mut AnnotationHolder, token: &SyntaxToken) {
    let kind = token.kind();
    if kind != SyntaxKind::IDENTIFIER.raw() && kind != SyntaxKind::SHA.raw() {
        return;
    }
    let Some(edition) = token
        .parent()
        .and_then(|parent| PsiNode::new(RsNode::from(parent)).edition(db))
    else {
        return;
    };

    if kind == SyntaxKind::IDENTIFIER.raw() {
        if edition < Edition::Edition2021 || token.text().starts_with("r#") {
            return;
        }
        let is_reserved_prefix = adjacent_next_token(token)
            .is_some_and(|next| next.kind() == SyntaxKind::SHA.raw() || is_plain_string(&next));
        if is_reserved_prefix {
            holder
                .new_annotation(
                    HighlightSeverity::Error,
                    RsBundle::message("inspection.message.prefix.is.unknown", &[&token.text()]),
                )
                .range(token.text_range())
                .create();
        }
        return;
    }

    if edition < Edition::Edition2024 {
        return;
    }
    if let Some(prev) = adjacent_prev_token(token) {
        let prev_kind = prev.kind();
        let is_closing_guard = is_plain_string(&prev)
            && adjacent_prev_token(&prev).is_some_and(|it| it.kind() == SyntaxKind::SHA.raw());
        if prev_kind == SyntaxKind::SHA.raw()
            || (prev_kind == SyntaxKind::IDENTIFIER.raw() && !prev.text().starts_with("r#"))
            || is_closing_guard
        {
            return;
        }
    }

    let mut hashes = 1;
    let mut last = token.clone();
    while let Some(next) = adjacent_next_token(&last) {
        if next.kind() != SyntaxKind::SHA.raw() {
            break;
        }
        hashes += 1;
        last = next;
    }
    let start = token.text_range().start();
    let (message, end) = match adjacent_next_token(&last).filter(is_plain_string) {
        Some(string) => {
            let mut end = string.text_range().end();
            let mut closing = string;
            for _ in 0..hashes {
                match adjacent_next_token(&closing).filter(|it| it.kind() == SyntaxKind::SHA.raw())
                {
                    Some(hash) => {
                        end = hash.text_range().end();
                        closing = hash;
                    }
                    None => break,
                }
            }
            ("inspection.message.reserved.guarded.string.literal", end)
        }
        None if hashes > 1 => (
            "inspection.message.reserved.multi.hash.token",
            last.text_range().end(),
        ),
        None => return,
    };
    holder
        .new_annotation(HighlightSeverity::Error, RsBundle::message(message, &[]))
        .range(TextRange::new(start, end))
        .create();
}

fn adjacent_next_token(token: &SyntaxToken) -> Option<SyntaxToken> {
    token
        .next_token()
        .filter(|next| next.text_range().start() == token.text_range().end())
}

fn adjacent_prev_token(token: &SyntaxToken) -> Option<SyntaxToken> {
    token
        .prev_token()
        .filter(|prev| prev.text_range().end() == token.text_range().start())
}

/// A string literal without prefix, like `"foo"`.
fn is_plain_string(token: &SyntaxToken) -> bool {
    token.kind() == SyntaxKind::STRING_LITERAL.raw() && token.text().starts_with('"')
}

/// The name identifier of `element` if it is an `RsNameIdentifierOwner`.
fn name_identifier(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<SyntaxToken> {
    AnyRsNamedElement::from_psi_node(element.clone())?;
    macro_rules! name_identifier_of {
        ($($node:ty),+ $(,)?) => {
            $(
                if let Some(owner) = element.cast::<$node>() {
                    return owner.name_identifier(db);
                }
            )+
        };
    }
    name_identifier_of!(
        RsLifetime,
        RsSelfParameter,
        RsLifetimeParameter,
        RsTypeParameter,
        RsConstParameter,
        RsFunction,
        RsPatBinding,
        RsConstant,
        RsAlias,
        RsExternCrateItem,
        RsModItem,
        RsModDeclItem,
        RsStructItem,
        RsEnumItem,
        RsEnumVariant,
        RsNamedFieldDecl,
        RsTraitItem,
        RsTraitAlias,
        RsTypeAlias,
        RsLabelDecl,
        RsMacro,
        RsMacroBinding,
        RsMacro2,
    );
    None
}

/// The kind of a generic parameter or argument, which have to follow in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TypeKind {
    Lifetime,
    Type,
    Const,
}

impl TypeKind {
    fn presentable_name(self) -> &'static str {
        match self {
            TypeKind::Lifetime => "lifetime",
            TypeKind::Type => "type",
            TypeKind::Const => "const",
        }
    }

    fn can_stand_after(self, prev: TypeKind) -> bool {
        self != TypeKind::Lifetime || prev == TypeKind::Lifetime
    }

    fn for_type(seeking_element: &SyntaxNode) -> Option<TypeKind> {
        let kind = seeking_element.kind();
        if kind == SyntaxKind::LIFETIME_PARAMETER.raw() || kind == SyntaxKind::LIFETIME.raw() {
            Some(TypeKind::Lifetime)
        } else if kind == SyntaxKind::TYPE_PARAMETER.raw() || RsTypeReference::can_cast(kind) {
            Some(TypeKind::Type)
        } else if kind == SyntaxKind::CONST_PARAMETER.raw() || RsExpr::can_cast(kind) {
            Some(TypeKind::Const)
        } else {
            None
        }
    }
}

/// The `extern` block declaring `item`.
fn foreign_mod_of<N: AstNode>(
    db: &RoverDb,
    item: &PsiNode<N>,
) -> Option<PsiNode<RsForeignModItem>> {
    item.context(db)?.cast::<RsForeignModItem>()
}

/// Inserts `unsafe` before the `extern` keyword of `foreign_mod`.
fn add_unsafe_to_extern_block_fix(
    db: &RoverDb,
    foreign_mod: &PsiNode<RsForeignModItem>,
) -> Option<Box<dyn LocalQuickFix>> {
    let abi = foreign_mod.syntax_node(db).extern_abi()?;
    let file = foreign_mod.containing_file(db)?;
    let fix = SubstituteTextFix::insert(
        db,
        RsBundle::message("intention.name.add.unsafe.to", &[&"extern block"]),
        &file,
        abi.syntax().text_range().start(),
        "unsafe ".to_owned(),
    )?;
    Some(Box::new(fix))
}

/// Reports the `safe` or `unsafe` `qualifier` of an item of `foreign_mod`, an `extern` block
/// without `unsafe`.
fn deny_safety_qualifier_in_safe_extern_block(
    db: &RoverDb,
    holder: &mut AnnotationHolder,
    qualifier: Option<SyntaxToken>,
    foreign_mod: &PsiNode<RsForeignModItem>,
) {
    if qualifier.is_none() {
        return;
    }
    deny_with(
        holder,
        qualifier,
        RsBundle::message(
            "inspection.message.items.in.extern.blocks.without.unsafe.cannot.have.safety.qualifiers",
            &[],
        ),
        None,
        HighlightSeverity::Error,
        add_unsafe_to_extern_block_fix(db, foreign_mod),
    );
}

/// Reports `message` at `highlight` if `present` is false.
fn require(
    holder: &mut AnnotationHolder,
    present: bool,
    message: String,
    highlight: Option<TextRange>,
) {
    if present {
        return;
    }
    if let Some(range) = highlight {
        holder
            .new_annotation(HighlightSeverity::Error, message)
            .range(range)
            .create();
    }
}

/// Reports `message` at `el` if it is present.
fn deny(holder: &mut AnnotationHolder, el: Option<impl Ranged>, message: String) {
    deny_with(holder, el, message, None, HighlightSeverity::Error, None);
}

/// Reports `message` with `severity` at `highlight` (or at `el`) if `el` is present.
fn deny_with(
    holder: &mut AnnotationHolder,
    el: Option<impl Ranged>,
    message: String,
    highlight: Option<TextRange>,
    severity: HighlightSeverity,
    fix: Option<Box<dyn LocalQuickFix>>,
) {
    let Some(el) = el else {
        return;
    };
    let mut builder = holder
        .new_annotation(severity, message)
        .range(highlight.unwrap_or_else(|| el.range()));
    if let Some(fix) = fix {
        builder = builder.with_fix(fix);
    }
    builder.create();
}

fn combined_range(ranges: impl IntoIterator<Item = Option<TextRange>>) -> Option<TextRange> {
    ranges.into_iter().flatten().reduce(|a, b| a.cover(b))
}

trait Ranged {
    fn range(&self) -> TextRange;
}

impl Ranged for SyntaxToken {
    fn range(&self) -> TextRange {
        self.text_range()
    }
}

impl Ranged for SyntaxNode {
    fn range(&self) -> TextRange {
        self.text_range()
    }
}

impl<N: AstNode> Ranged for PsiNode<N> {
    fn range(&self) -> TextRange {
        self.text_range()
    }
}

/// The leaves following `element`, skipping whitespace, IntelliJ's `nextVisibleLeaf`.
fn right_visible_leaves(element: &SyntaxToken) -> impl Iterator<Item = SyntaxToken> {
    std::iter::successors(element.next_token(), SyntaxToken::next_token)
        .filter(|it| !it.text().trim().is_empty())
}

fn first_lower(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn token_key(token: &SyntaxToken) -> NodeKey {
    NodeKey::new(
        token.tree_id(),
        SyntaxNodePtr {
            raw_kind: token.kind(),
            range: token.text_range(),
        },
    )
}

/// Adds `diagnostic` to `holder` with its quick fixes, IntelliJ-Rust's
/// `RsDiagnostic.addToHolder(AnnotationHolder)`. `context` is a node of the tree of the
/// diagnostic, used to find the elements its fixes refer to.
fn add_diagnostic(
    db: &RoverDb,
    holder: &mut AnnotationHolder,
    context: &SyntaxNode,
    diagnostic: &RsDiagnostic,
) {
    let prepared = diagnostic.prepare(db);
    let mut fixes: Vec<Box<dyn LocalQuickFix>> = prepared
        .fixes
        .iter()
        .filter_map(|it| quick_fix(db, context, &it.fix))
        .collect();
    if let RsDiagnosticKind::RustHasNoIncDecOperator { element } = &diagnostic.kind
        && let Some(operator) = element.psi().try_syntax(db)
        && let Some(fix) = ReplaceIncDecOperatorFix::create(db, &operator.into())
    {
        fixes.push(Box::new(fix));
    }

    let (severity, highlight_type) = match prepared.severity {
        Severity::Info => (
            HighlightSeverity::Information,
            ProblemHighlightType::Information,
        ),
        Severity::Warn => (HighlightSeverity::Warning, ProblemHighlightType::Warning),
        Severity::Error => (HighlightSeverity::Error, ProblemHighlightType::GenericError),
        Severity::UnknownSymbol => (
            HighlightSeverity::Error,
            ProblemHighlightType::LikeUnknownSymbol,
        ),
    };
    let mut builder = holder
        .new_annotation(severity, prepared.message())
        .tooltip(prepared.full_description())
        .range(diagnostic.text_range())
        .highlight_type(highlight_type);
    if let Some(error_code) = prepared.error_code {
        builder = builder.error_code(error_code.code());
    }
    if let Some(text_attributes) = prepared.text_attributes {
        builder = builder.text_attributes(text_attributes);
    }
    for fix in fixes {
        builder = builder.with_fix(fix);
    }
    builder.create();
}

/// Passes a quick fix created here through an [`RsDiagnostic`].
fn ide_fix(fix: impl LocalQuickFix + 'static) -> FixDescriptor {
    let fix: Arc<dyn LocalQuickFix> = Arc::new(fix);
    FixDescriptor::Ide(IdeFix(Arc::new(fix)))
}

/// The quick fix `fix` describes.
fn quick_fix(
    db: &RoverDb,
    context: &SyntaxNode,
    fix: &FixDescriptor,
) -> Option<Box<dyn LocalQuickFix>> {
    Some(match fix {
        FixDescriptor::AddFeatureAttribute {
            feature_name,
            element,
        } => Box::new(AddFeatureAttributeFix::new(
            feature_name.to_string(),
            resolve_key(context, *element)?,
        )),
        FixDescriptor::RemoveStructLiteralField {
            field,
            removing_field_name,
        } => Box::new(RemoveStructLiteralFieldFix::new(
            field.clone(),
            removing_field_name.clone(),
        )),
        FixDescriptor::RemoveElement {
            element,
            removing_element_name,
        } => Box::new(RemoveElementFix::new(
            resolve_key(context, *element)?,
            removing_element_name.clone(),
        )),
        FixDescriptor::MakePublic {
            element,
            element_name,
            within_one_crate,
        } => Box::new(MakePublicFix::create_if_compatible(
            db,
            element,
            element_name.as_deref(),
            *within_one_crate,
        )?),
        FixDescriptor::AddMutable { binding } => Box::new(AddMutableFix::new(
            db,
            AnyRsNamedElement::from_psi_node(binding.clone())?,
        )),
        FixDescriptor::ConvertBlockToLoop { element } => {
            Box::new(RsConvertBlockToLoopFix::new(element.clone()))
        }
        FixDescriptor::Ide(IdeFix(fix)) => Box::new(SharedFix(
            fix.downcast_ref::<Arc<dyn LocalQuickFix>>()?.clone(),
        )),
    })
}

/// The node or token `key` identifies in the tree of `context`.
fn resolve_key(context: &SyntaxNode, key: NodeKey) -> Option<SyntaxElement> {
    let root = context.root();
    if root.tree_id() != key.tree_id || !root.text_range().contains_range(key.ptr.range) {
        return None;
    }
    let mut element = root.covering_element(key.ptr.range);
    loop {
        if element.kind() == key.ptr.raw_kind && element.text_range() == key.ptr.range {
            return Some(element);
        }
        element = SyntaxElement::Node(element.parent()?);
    }
}

/// A quick fix shared between a diagnostic and the annotation it is reported with.
struct SharedFix(Arc<dyn LocalQuickFix>);

impl LocalQuickFix for SharedFix {
    fn name(&self) -> String {
        self.0.name()
    }

    fn family_name(&self) -> String {
        self.0.family_name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        self.0.apply(ctx)
    }

    fn starts_in_write_action(&self) -> bool {
        self.0.starts_in_write_action()
    }

    fn available_in_batch_mode(&self) -> bool {
        self.0.available_in_batch_mode()
    }

    fn supports_macros(&self) -> bool {
        self.0.supports_macros()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_kinds_order() {
        use TypeKind::*;
        assert!(Lifetime.can_stand_after(Lifetime));
        assert!(!Lifetime.can_stand_after(Type));
        assert!(!Lifetime.can_stand_after(Const));
        assert!(Type.can_stand_after(Const));
        assert!(Const.can_stand_after(Type));
    }

    #[test]
    fn lowercases_first_char() {
        assert_eq!(first_lower("Method `foo`"), "method `foo`");
        assert_eq!(first_lower(""), "");
    }
}
