//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/structure/RsBreadcrumbsInfoProvider.kt

use rover_base::constants::RsLanguage;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsMacroDefinitionBase, AnyRsNamedElement, RsExprExt, RsLabeledExpression, RsLambdaExprExt,
    RsNamedElement, RsReferenceElementBase, RsTypeReferenceExt,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsCondition, RsExpr, RsLabelDecl, RsMatchArm, RsPathType};
use rover_syntax::token_set::TokenSet;

/// The breadcrumbs of Rust code: named items, impls, functions, macros and the control flow
/// expressions containing the caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsBreadcrumbsInfoProvider;

trait RsElementHandler {
    fn accepts(&self, db: &RoverDb, e: &AnyRsElement) -> bool;

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String;
}

const HANDLERS: &[&dyn RsElementHandler] = &[
    &RsNamedHandler,
    &RsImplHandler,
    &RsBlockExprHandler,
    &RsMacroHandler,
    &RsFunctionHandler,
    &RsIfHandler,
    &RsElseHandler,
    &RsLoopHandler,
    &RsForHandler,
    &RsWhileHandler,
    &RsMatchHandler,
    &RsMatchArmHandler,
    &RsLambdaHandler,
];

const LANGUAGES: &[RsLanguage] = &[RsLanguage];

/// Named items shown by their name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsNamedHandler;

impl RsNamedHandler {
    pub const SUITABLE_CLASSES: TokenSet = TokenSet::new(&[
        SyntaxKind::STRUCT_ITEM.raw(),
        SyntaxKind::ENUM_ITEM.raw(),
        SyntaxKind::TRAIT_ITEM.raw(),
        SyntaxKind::MOD_ITEM.raw(),
        SyntaxKind::MOD_DECL_ITEM.raw(),
        SyntaxKind::EXTERN_CRATE_ITEM.raw(),
        SyntaxKind::CONSTANT.raw(),
        SyntaxKind::TYPE_ALIAS.raw(),
        SyntaxKind::TRAIT_ALIAS.raw(),
        SyntaxKind::ENUM_VARIANT.raw(),
        SyntaxKind::NAMED_FIELD_DECL.raw(),
    ]);
}

impl RsElementHandler for RsNamedHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        RsNamedHandler::SUITABLE_CLASSES.contains(e.raw_kind())
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        let name = e
            .cast::<AnyRsNamedElement>()
            .and_then(|e| e.name(db))
            .map_or_else(|| "null".to_owned(), |name| name.to_string());
        name
    }
}

struct RsImplHandler;

impl RsElementHandler for RsImplHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::ImplItem(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        let AnyRsElement::ImplItem(e) = e else {
            return String::new();
        };
        let type_reference = e.type_reference(db);
        let type_name = type_reference
            .as_ref()
            .and_then(|type_reference| type_reference.skip_parens(db).cast::<RsPathType>())
            .and_then(|path_type| path_type.path(db))
            .and_then(|path| path.reference_name(db))
            .map(|name| name.to_string())
            .or_else(|| type_reference.map(|type_reference| type_reference.text(db)));
        let Some(type_name) = type_name else {
            return String::new();
        };

        let trait_name = e
            .trait_ref(db)
            .and_then(|trait_ref| trait_ref.path(db))
            .and_then(|path| path.reference_name(db));
        match trait_name {
            Some(trait_name) => format!("{trait_name} for {type_name}"),
            None => format!("impl {type_name}"),
        }
    }
}

struct RsBlockExprHandler;

impl RsElementHandler for RsBlockExprHandler {
    fn accepts(&self, db: &RoverDb, e: &AnyRsElement) -> bool {
        let AnyRsElement::BlockExpr(block_expr) = e else {
            return false;
        };
        block_expr
            .parent(db)
            .is_some_and(|parent| parent.kind() == SyntaxKind::LET_DECL)
            || (!db.is_dumb_mode()
                && block_expr
                    .cast::<RsExpr>()
                    .is_some_and(|expr| expr.is_tail_expr(db)))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        let AnyRsElement::BlockExpr(e) = e else {
            return String::new();
        };
        let mut buf = String::new();
        append_label_info(db, &mut buf, e.label_decl(db).as_ref());
        buf.push_str("{...}");
        buf
    }
}

struct RsMacroHandler;

impl RsElementHandler for RsMacroHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        AnyRsMacroDefinitionBase::can_cast(e.raw_kind())
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        let name = e
            .cast::<AnyRsMacroDefinitionBase>()
            .and_then(|e| e.name(db));
        format!("{}!", name.as_deref().unwrap_or("null"))
    }
}

struct RsFunctionHandler;

impl RsElementHandler for RsFunctionHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::Function(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        let AnyRsElement::Function(e) = e else {
            return String::new();
        };
        format!("{}()", e.name(db).as_deref().unwrap_or("null"))
    }
}

struct RsIfHandler;

impl RsElementHandler for RsIfHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::IfExpr(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        let AnyRsElement::IfExpr(e) = e else {
            return String::new();
        };
        let mut buf = "if".to_owned();
        append_condition_info(&mut buf, e.syntax_node(db).condition().as_ref());
        buf
    }
}

struct RsElseHandler;

impl RsElementHandler for RsElseHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::ElseBranch(_))
    }

    fn element_info(&self, _db: &RoverDb, _e: &AnyRsElement) -> String {
        "else".to_owned()
    }
}

struct RsLoopHandler;

impl RsElementHandler for RsLoopHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::LoopExpr(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        let AnyRsElement::LoopExpr(e) = e else {
            return String::new();
        };
        let mut buf = String::new();
        append_label_info(db, &mut buf, e.label_decl(db).as_ref());
        buf.push_str("loop");
        buf
    }
}

struct RsForHandler;

impl RsElementHandler for RsForHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::ForExpr(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        let AnyRsElement::ForExpr(e) = e else {
            return String::new();
        };
        let mut buf = String::new();
        append_label_info(db, &mut buf, e.label_decl(db).as_ref());
        buf.push_str("for");

        let for_expr = e.syntax_node(db);
        if for_expr.block().is_some() {
            if let Some(pat) = for_expr.pat() {
                buf.push(' ');
                buf.push_str(&pat.syntax().text());
            }
            buf.push_str(" in ");
            match for_expr.expr() {
                Some(expr) => buf.push_str(&truncate(&expr.syntax().text(), TextKind::Info)),
                None => buf.push_str("null"),
            }
        } else {
            buf.push_str(" {...}");
        }
        buf
    }
}

struct RsWhileHandler;

impl RsElementHandler for RsWhileHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::WhileExpr(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        let AnyRsElement::WhileExpr(e) = e else {
            return String::new();
        };
        let mut buf = String::new();
        append_label_info(db, &mut buf, e.label_decl(db).as_ref());
        buf.push_str("while");
        append_condition_info(&mut buf, e.syntax_node(db).condition().as_ref());
        buf
    }
}

struct RsMatchHandler;

impl RsMatchHandler {
    fn build_text(db: &RoverDb, expr: &PsiNode<RsExpr>, kind: TextKind) -> String {
        truncate(&expr.text(db), kind)
    }
}

impl RsElementHandler for RsMatchHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::MatchExpr(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        let AnyRsElement::MatchExpr(e) = e else {
            return String::new();
        };
        let mut buf = "match".to_owned();
        if let Some(expr) = e.expr(db) {
            if expr.kind() == SyntaxKind::BLOCK_EXPR && e.syntax_node(db).match_body().is_none() {
                buf.push_str(" {...}");
            } else {
                buf.push(' ');
                buf.push_str(&RsMatchHandler::build_text(db, &expr, TextKind::Info));
            }
        }
        buf
    }
}

struct RsMatchArmHandler;

impl RsMatchArmHandler {
    fn build_text(db: &RoverDb, arm: &PsiNode<RsMatchArm>, kind: TextKind) -> String {
        let pat = arm
            .syntax_node(db)
            .pat()
            .map(|pat| pat.syntax().text())
            .unwrap_or_default();
        format!("{} =>", truncate(&pat, kind))
    }
}

impl RsElementHandler for RsMatchArmHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::MatchArm(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        let AnyRsElement::MatchArm(e) = e else {
            return String::new();
        };
        RsMatchArmHandler::build_text(db, e, TextKind::Info)
    }
}

struct RsLambdaHandler;

impl RsElementHandler for RsLambdaHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::LambdaExpr(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        let AnyRsElement::LambdaExpr(e) = e else {
            return String::new();
        };
        let node = e.syntax_node(db);
        let modifiers: String = [node.const_(), node.static_(), e.async_(db), node.move_()]
            .into_iter()
            .flatten()
            .map(|it| format!("{} ", it.text()))
            .collect();
        let parameters = e
            .value_parameter_list(db)
            .map(|list| list.text(db))
            .unwrap_or_default();
        format!("{modifiers}{parameters} {{...}}")
    }
}

fn handler(db: &RoverDb, e: &AnyRsElement) -> Option<&'static dyn RsElementHandler> {
    HANDLERS
        .iter()
        .copied()
        .find(|handler| handler.accepts(db, e))
}

impl RsBreadcrumbsInfoProvider {
    pub const ELLIPSIS: &str = "\u{2026}";

    pub fn languages(&self) -> &'static [RsLanguage] {
        LANGUAGES
    }

    pub fn accept_element(&self, db: &RoverDb, e: &PsiNode<RsNode>) -> bool {
        AnyRsElement::from_psi_node(e.clone()).is_some_and(|e| handler(db, &e).is_some())
    }

    pub fn get_element_info(&self, db: &RoverDb, e: &PsiNode<RsNode>) -> String {
        AnyRsElement::from_psi_node(e.clone())
            .and_then(|e| self.get_breadcrumb(db, &e))
            .unwrap_or_else(|| {
                tracing::error!("no breadcrumb is provided for {e:?}");
                String::new()
            })
    }

    pub fn get_element_tooltip(&self, _db: &RoverDb, _e: &PsiNode<RsNode>) -> Option<String> {
        None
    }

    pub fn get_breadcrumb(&self, db: &RoverDb, e: &AnyRsElement) -> Option<String> {
        handler(db, e).map(|handler| handler.element_info(db, e))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TextKind {
    Info,
    #[allow(dead_code)]
    Tooltip,
}

impl TextKind {
    fn max_text_length(self) -> usize {
        match self {
            TextKind::Info => 16,
            TextKind::Tooltip => 100,
        }
    }
}

fn truncate(text: &str, kind: TextKind) -> String {
    let max_length = kind.max_text_length();
    if text.chars().count() > max_length {
        let prefix_length = max_length - RsBreadcrumbsInfoProvider::ELLIPSIS.chars().count();
        let prefix: String = text.chars().take(prefix_length).collect();
        format!("{prefix}{}", RsBreadcrumbsInfoProvider::ELLIPSIS)
    } else {
        text.to_owned()
    }
}

fn append_label_info(db: &RoverDb, buf: &mut String, label_decl: Option<&PsiNode<RsLabelDecl>>) {
    if let Some(label_decl) = label_decl {
        buf.push_str(&label_decl.text(db));
        buf.push(' ');
    }
}

fn append_condition_info(buf: &mut String, condition: Option<&RsCondition>) {
    let Some(condition) = condition else {
        return;
    };
    if matches!(condition.expr(), Some(RsExpr::BlockExpr(_))) {
        buf.push_str(" {...}");
    } else {
        buf.push(' ');
        buf.push_str(&truncate(&condition.syntax().text(), TextKind::Info));
    }
}
