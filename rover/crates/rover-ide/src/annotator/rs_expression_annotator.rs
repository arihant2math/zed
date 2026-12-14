//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/annotator/RsExpressionAnnotator.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsFieldDecl, AnyRsFieldsOwner, CfgUtilsExt, RsFieldsOwnerExt, RsNamedElement,
    RsReferenceElement, RsReferenceElementBase, RsStructItemExt, RsStructKind, RsTupleFieldDeclExt,
    cfg_enabled_elements,
};
use rover_core::resolve::ref_::RsPathReferenceImplExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBinaryExpr, RsCondition, RsExpr, RsForExpr, RsMatchExpr, RsParenExpr, RsPath, RsRetExpr,
    RsStructLiteral, RsStructLiteralBody, RsStructLiteralField,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::annotator::annotator_base::AnnotatorBase;
use crate::fixes::add_struct_fields_fix::AddStructFieldsFix;
use crate::fixes::create_struct_field_from_constructor_fix::CreateStructFieldFromConstructorFix;
use crate::fixes::remove_redundant_parentheses_fix::RemoveRedundantParenthesesFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{
    AnnotationBuilder, AnnotationHolder, HighlightSeverity, ProblemHighlightType,
    RsAnnotationHolder,
};

/// Reports redundant parentheses and unknown, duplicated and missing fields of struct literals.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsExpressionAnnotator;

impl AnnotatorBase for RsExpressionAnnotator {
    const NAME: &'static str = "RsExpressionAnnotator";

    fn annotate_internal(
        &self,
        db: &RoverDb,
        element: &SyntaxElement,
        holder: &mut AnnotationHolder,
    ) {
        let SyntaxElement::Node(node) = element else {
            return;
        };
        let psi = PsiNode::new(RsNode::from(node.clone()));
        let mut holder = RsAnnotationHolder::new(holder);
        warn_redundant_parentheses(db, &psi, &mut holder);

        if let Some(literal) = psi.cast::<RsStructLiteral>() {
            let decl = literal
                .syntax_node(db)
                .path()
                .map(PsiNode::new)
                .and_then(|path| path.reference(db))
                .and_then(|reference| reference.deep_resolve(db))
                .and_then(|element| element.cast::<AnyRsFieldsOwner>());
            if let Some(decl) = decl {
                check_struct_literal(db, &mut holder, &decl, &literal);
            }
        }
    }
}

fn check_struct_literal(
    db: &RoverDb,
    holder: &mut RsAnnotationHolder<'_>,
    decl: &AnyRsFieldsOwner,
    literal: &PsiNode<RsStructLiteral>,
) {
    let Some(body) = literal
        .syntax_node(db)
        .struct_literal_body()
        .map(PsiNode::new)
    else {
        return;
    };
    let fields = cfg_enabled_elements(db, struct_literal_fields(db, &body));
    let fields_with_known_cfg: Vec<_> = fields
        .iter()
        .filter(|it| !it.cfg_unknown)
        .map(|it| it.element.clone())
        .collect();

    for field in fields.iter().map(|it| &it.element) {
        let resolves_to_field_decl = field
            .reference(db)
            .map(|reference| reference.multi_resolve(db))
            .unwrap_or_default()
            .iter()
            .any(|element| element.cast::<AnyRsFieldDecl>().is_some());
        if resolves_to_field_decl {
            continue;
        }
        let Some(name_element) = field.reference_name_element(db) else {
            continue;
        };
        let Some(builder) = new_error_annotation_for_token(
            db,
            holder,
            &name_element,
            RsBundle::message("inspection.message.no.such.field", &[]),
        ) else {
            continue;
        };

        let mut builder = builder;
        if let Some(fix) = CreateStructFieldFromConstructorFix::try_create(db, field) {
            builder = builder.with_fix(Box::new(fix));
        }
        builder
            .highlight_type(ProblemHighlightType::LikeUnknownSymbol)
            .create();
    }

    for field in find_duplicate_references(db, &fields_with_known_cfg) {
        let Some(name_element) = field.reference_name_element(db) else {
            continue;
        };
        if let Some(builder) = new_error_annotation_for_token(
            db,
            holder,
            &name_element,
            RsBundle::message("inspection.message.duplicate.field", &[]),
        ) {
            builder.create();
        }
    }

    // Functional update, no need to declare all the fields
    if body.syntax_node(db).dotdot().is_some() {
        return;
    }

    if let AnyRsFieldsOwner::StructItem(item) = decl
        && item.struct_kind(db) == RsStructKind::Union
    {
        return;
    }

    if calculate_missing_fields(db, &body, decl).is_empty() {
        return;
    }
    if !literal.exists_after_expansion(db) {
        return;
    }

    let Some(struct_name) = literal.descendant_of_type_strict::<PsiNode<RsPath>>(db) else {
        return;
    };
    let fix_range = literal.text_range();
    holder
        .holder
        .new_annotation(
            HighlightSeverity::Error,
            RsBundle::message("inspection.message.some.fields.are.missing", &[]),
        )
        .range(struct_name.text_range())
        .with_fix_in_range(
            Box::new(AddStructFieldsFix::new(literal.clone(), false)),
            fix_range,
        )
        .with_fix_in_range(
            Box::new(AddStructFieldsFix::new(literal.clone(), true)),
            fix_range,
        )
        .create();
}

fn struct_literal_fields(
    db: &RoverDb,
    body: &PsiNode<RsStructLiteralBody>,
) -> Vec<PsiNode<RsStructLiteralField>> {
    body.syntax_node(db)
        .struct_literal_field_list()
        .map(PsiNode::new)
        .collect()
}

/// An error annotation of `token`, as `RsAnnotationHolder::new_error_annotation` creates for
/// elements: omitted if the token does not exist after macro expansion or has no counterpart in
/// the annotated file.
fn new_error_annotation_for_token<'h>(
    db: &RoverDb,
    holder: &'h mut RsAnnotationHolder<'_>,
    token: &SyntaxToken,
    message: String,
) -> Option<AnnotationBuilder<'h>> {
    let parent = PsiNode::new(RsNode::from(token.parent()?));
    let session = holder.current_annotation_session();
    let mapper = session.expansion_mapper.as_ref();
    if mapper.is_some_and(|mapper| !mapper.exists_after_expansion(db, &parent)) {
        return None;
    }
    let range = if session.is_in_annotated_tree(&parent) {
        token.text_range()
    } else {
        let parent_start = parent.text_range().start();
        let (source, range) =
            mapper?.map_to_macro_call(db, &parent, token.text_range() - parent_start)?;
        if !session.is_in_annotated_tree(&source) {
            return None;
        }
        range + source.text_range().start()
    };
    Some(
        holder
            .holder
            .new_annotation(HighlightSeverity::Error, message)
            .range(range),
    )
}

fn warn_redundant_parentheses(
    db: &RoverDb,
    element: &PsiNode<RsNode>,
    holder: &mut RsAnnotationHolder<'_>,
) {
    let (expr, message) = match element.kind() {
        SyntaxKind::CONDITION => (
            element
                .cast::<RsCondition>()
                .and_then(|it| it.syntax_node(db).expr()),
            "inspection.message.predicate.expression.has.unnecessary.parentheses",
        ),
        SyntaxKind::RET_EXPR => (
            element
                .cast::<RsRetExpr>()
                .and_then(|it| it.syntax_node(db).expr()),
            "inspection.message.return.expression.has.unnecessary.parentheses",
        ),
        SyntaxKind::MATCH_EXPR => (
            element
                .cast::<RsMatchExpr>()
                .and_then(|it| it.syntax_node(db).expr()),
            "inspection.message.match.expression.has.unnecessary.parentheses",
        ),
        SyntaxKind::FOR_EXPR => (
            element
                .cast::<RsForExpr>()
                .and_then(|it| it.syntax_node(db).expr()),
            "inspection.message.for.loop.expression.has.unnecessary.parentheses",
        ),
        SyntaxKind::PAREN_EXPR => {
            if element
                .parent(db)
                .is_some_and(|parent| parent.kind() == SyntaxKind::PAREN_EXPR)
            {
                return;
            }
            (
                element
                    .cast::<RsParenExpr>()
                    .and_then(|it| it.syntax_node(db).expr()),
                "inspection.message.redundant.parentheses.in.expression",
            )
        }
        _ => return,
    };
    warn_if_parens(db, expr, message, holder);
}

fn warn_if_parens(
    db: &RoverDb,
    expr: Option<RsExpr>,
    message: &str,
    holder: &mut RsAnnotationHolder<'_>,
) {
    let Some(paren) = expr
        .and_then(|expr| RsParenExpr::cast(expr.syntax().clone()))
        .map(PsiNode::new)
    else {
        return;
    };
    if !can_warn(db, &paren) {
        return;
    }
    let fixes: Vec<Box<dyn LocalQuickFix>> =
        vec![Box::new(RemoveRedundantParenthesesFix::new(paren.clone()))];
    holder.create_weak_warning_annotation(db, &paren, Some(RsBundle::message(message, &[])), fixes);
}

fn can_warn(db: &RoverDb, expr: &PsiNode<RsParenExpr>) -> bool {
    let in_condition_or_scrutinee = expr.contexts(db).any(|context| {
        matches!(
            context.kind(),
            SyntaxKind::CONDITION | SyntaxKind::MATCH_EXPR | SyntaxKind::FOR_EXPR
        )
    });
    if !in_condition_or_scrutinee {
        return true;
    }

    let mut children = expr.syntax_node(db).syntax().children();
    let child = match (children.next(), children.next()) {
        (Some(child), None) => child,
        _ => return true,
    };
    match SyntaxKind::from_raw(child.kind()) {
        Some(SyntaxKind::STRUCT_LITERAL) => false,
        Some(SyntaxKind::BINARY_EXPR) => RsBinaryExpr::cast(child).is_none_or(|binary| {
            binary
                .expr_list()
                .all(|operand| operand.syntax().kind() != SyntaxKind::STRUCT_LITERAL.raw())
        }),
        _ => true,
    }
}

fn find_duplicate_references(
    db: &RoverDb,
    fields: &[PsiNode<RsStructLiteralField>],
) -> Vec<PsiNode<RsStructLiteralField>> {
    let mut names = FxHashSet::<SmolStr>::default();
    let mut result = Vec::new();
    for field in fields {
        let Some(name) = field.reference_name(db) else {
            continue;
        };
        if !names.insert(name) {
            result.push(field.clone());
        }
    }
    result
}

/// The fields of `decl` not initialized in the struct literal body `expr`.
pub fn calculate_missing_fields(
    db: &RoverDb,
    expr: &PsiNode<RsStructLiteralBody>,
    decl: &AnyRsFieldsOwner,
) -> Vec<AnyRsFieldDecl> {
    let declared_fields: FxHashSet<SmolStr> =
        cfg_enabled_elements(db, struct_literal_fields(db, expr))
            .iter()
            .filter_map(|field| field.element.reference_name(db))
            .collect();
    decl.fields(db)
        .into_iter()
        .filter(|field| field_name(db, field).is_none_or(|name| !declared_fields.contains(&name)))
        .collect()
}

fn field_name(db: &RoverDb, field: &AnyRsFieldDecl) -> Option<SmolStr> {
    match field {
        AnyRsFieldDecl::NamedFieldDecl(field) => RsNamedElement::name(field, db),
        AnyRsFieldDecl::TupleFieldDecl(field) => RsTupleFieldDeclExt::name(field, db),
    }
}
