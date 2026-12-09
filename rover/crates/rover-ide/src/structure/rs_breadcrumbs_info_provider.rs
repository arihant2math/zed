//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/structure/RsBreadcrumbsInfoProvider.kt

use rover_base::constants::RsLanguage;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::AnyRsMacroDefinitionBase;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsLabelDecl, RsMatchArm};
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
        todo!()
    }
}

struct RsImplHandler;

impl RsElementHandler for RsImplHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::ImplItem(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        todo!()
    }
}

struct RsBlockExprHandler;

impl RsElementHandler for RsBlockExprHandler {
    fn accepts(&self, db: &RoverDb, e: &AnyRsElement) -> bool {
        todo!()
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        todo!()
    }
}

struct RsMacroHandler;

impl RsElementHandler for RsMacroHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        AnyRsMacroDefinitionBase::can_cast(e.raw_kind())
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        todo!()
    }
}

struct RsFunctionHandler;

impl RsElementHandler for RsFunctionHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::Function(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        todo!()
    }
}

struct RsIfHandler;

impl RsElementHandler for RsIfHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::IfExpr(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        todo!()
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
        todo!()
    }
}

struct RsForHandler;

impl RsElementHandler for RsForHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::ForExpr(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        todo!()
    }
}

struct RsWhileHandler;

impl RsElementHandler for RsWhileHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::WhileExpr(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        todo!()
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
        todo!()
    }
}

struct RsMatchArmHandler;

impl RsMatchArmHandler {
    fn build_text(db: &RoverDb, arm: &PsiNode<RsMatchArm>, kind: TextKind) -> String {
        todo!()
    }
}

impl RsElementHandler for RsMatchArmHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::MatchArm(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        todo!()
    }
}

struct RsLambdaHandler;

impl RsElementHandler for RsLambdaHandler {
    fn accepts(&self, _db: &RoverDb, e: &AnyRsElement) -> bool {
        matches!(e, AnyRsElement::LambdaExpr(_))
    }

    fn element_info(&self, db: &RoverDb, e: &AnyRsElement) -> String {
        todo!()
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
