//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/RsContextType.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextSize;
use rover_core::doc::psi::RsDocComment;
use rover_core::psi::element::{AnyRsMod, FILE_KINDS, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::AnyRsAttr;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsBlock, RsExprStmt, RsFieldLookup, RsLabel, RsLitExpr, RsMacro, RsMacroCall, RsMethodCall,
    RsPat, RsPath, RsStructItem,
};
use rover_syntax::token_type::{RS_COMMENTS, RS_ITEMS};

use crate::framework::action::find_element_at;
use crate::highlight::RsHighlighter;

/// The position a live template is expanded at, IntelliJ's `TemplateActionContext`.
#[derive(Debug, Clone)]
pub struct TemplateActionContext {
    pub file: RsFileBase,
    pub start_offset: TextSize,
}

/// The places a live template can be applicable in, IntelliJ's `TemplateContextType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsContextType {
    Generic,
    Statement,
    Expression,
    Item,
    Struct,
    Mod,
    Attribute,
}

impl RsContextType {
    /// All context types in the order of their registration.
    pub const ALL: [RsContextType; 7] = [
        RsContextType::Generic,
        RsContextType::Statement,
        RsContextType::Expression,
        RsContextType::Item,
        RsContextType::Struct,
        RsContextType::Mod,
        RsContextType::Attribute,
    ];

    pub fn context_id(&self) -> &'static str {
        match self {
            RsContextType::Generic => "RUST_FILE",
            RsContextType::Statement => "RUST_STATEMENT",
            RsContextType::Expression => "RUST_EXPRESSION",
            RsContextType::Item => "RUST_ITEM",
            RsContextType::Struct => "RUST_STRUCT",
            RsContextType::Mod => "RUST_MOD",
            RsContextType::Attribute => "RUST_ATTRIBUTE",
        }
    }

    pub fn base_context_id(&self) -> Option<&'static str> {
        match self {
            RsContextType::Generic => None,
            RsContextType::Statement | RsContextType::Expression | RsContextType::Item => {
                Some("RUST_FILE")
            }
            RsContextType::Struct | RsContextType::Mod | RsContextType::Attribute => {
                Some("RUST_ITEM")
            }
        }
    }

    pub fn presentable_name(&self) -> String {
        let key = match self {
            RsContextType::Generic => "label.rust",
            RsContextType::Statement => "label.statement",
            RsContextType::Expression => "label.expression",
            RsContextType::Item => "label.item",
            RsContextType::Struct => "label.structure",
            RsContextType::Mod => "label.module",
            RsContextType::Attribute => "label.attribute",
        };
        RsBundle::message(key, &[])
    }

    pub fn is_in_context(&self, db: &RoverDb, context: &TemplateActionContext) -> bool {
        let root = context.file.syntax(db);
        let Some(token) = find_element_at(&root, context.start_offset) else {
            return false;
        };
        if RS_COMMENTS.contains(token.kind()) {
            return false;
        }
        let Some(parent) = token.parent() else {
            return false;
        };
        if RsLitExpr::can_cast(parent.kind()) {
            return false;
        }
        let parent = PsiNode::new(RsNode::from(parent));
        self.is_in_context_at(
            db,
            &Position {
                start: token.text_range().start(),
                scope: parent.clone(),
                parent: Some(parent),
            },
        )
    }

    pub fn is_in_context_element(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        self.is_in_context_at(
            db,
            &Position {
                start: element.text_range().start(),
                scope: element.clone(),
                parent: element.parent(db),
            },
        )
    }

    fn is_in_context_at(&self, db: &RoverDb, position: &Position) -> bool {
        match self {
            RsContextType::Generic => true,
            RsContextType::Statement => {
                // Used to support cases when identifier is parsed together with next statement, e.g.:
                // fn main() {
                //     p/*caret*/
                //     ::foo();
                // }
                let Some(stmt) = position
                    .parent
                    .as_ref()
                    .and_then(|parent| parent.ancestor_or_self::<PsiNode<RsExprStmt>>(db))
                else {
                    return false;
                };
                position.start == stmt.text_range().start()
            }
            RsContextType::Expression => {
                // We are inside block but there is no item nor attr between
                let Some(owner) = owner(db, &position.scope) else {
                    return false;
                };
                if !RsBlock::can_cast(owner.raw_kind()) {
                    return false;
                }
                let Some(parent) = &position.parent else {
                    return true;
                };

                // foo::element
                if RsPath::cast(parent.syntax(db)).is_some_and(|path| path.coloncolon().is_some()) {
                    return false;
                }

                // foo.element, foo.element(), 'label
                !(RsFieldLookup::can_cast(parent.raw_kind())
                    || RsMethodCall::can_cast(parent.raw_kind())
                    || RsLabel::can_cast(parent.raw_kind()))
            }
            // We are inside item but there is no block between
            RsContextType::Item => {
                owner(db, &position.scope).is_some_and(|owner| RS_ITEMS.contains(owner.raw_kind()))
            }
            // Structs can't be nested or contain other expressions,
            // so it is ok to look for any Struct ancestor.
            RsContextType::Struct => position.parent.as_ref().is_some_and(|parent| {
                parent
                    .ancestor_or_self::<PsiNode<RsStructItem>>(db)
                    .is_some()
            }),
            // We are inside RsMod
            RsContextType::Mod => owner(db, &position.scope)
                .is_some_and(|owner| AnyRsMod::KINDS.contains(owner.raw_kind())),
            RsContextType::Attribute => position
                .parent
                .as_ref()
                .is_some_and(|parent| parent.ancestor_or_self::<AnyRsAttr>(db).is_some()),
        }
    }

    pub fn create_highlighter(&self) -> RsHighlighter {
        RsHighlighter
    }
}

/// An element of the tree: either a node or a leaf, which is represented by its parent node.
struct Position {
    start: TextSize,
    /// The node the element itself is, or the parent of a leaf.
    scope: PsiNode<RsNode>,
    /// The parent of the element.
    parent: Option<PsiNode<RsNode>>,
}

/// The nearest element, starting with `element`, that bounds the context of a template.
fn owner(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<PsiNode<RsNode>> {
    element.ancestors(db).find(|node| {
        let kind = node.raw_kind();
        RsBlock::can_cast(kind)
            || RsPat::can_cast(kind)
            || RS_ITEMS.contains(kind)
            || FILE_KINDS.contains(kind)
            || AnyRsAttr::KINDS.contains(kind)
            || RsDocComment::can_cast(kind)
            || RsMacro::can_cast(kind)
            || RsMacroCall::can_cast(kind)
    })
}
