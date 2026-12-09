//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/RsContextType.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextSize;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;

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
        todo!()
    }

    pub fn is_in_context_element(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        match self {
            RsContextType::Generic => true,
            RsContextType::Statement => todo!(),
            RsContextType::Expression => todo!(),
            RsContextType::Item => todo!(),
            RsContextType::Struct => todo!(),
            RsContextType::Mod => todo!(),
            RsContextType::Attribute => todo!(),
        }
    }

    pub fn create_highlighter(&self) -> RsHighlighter {
        RsHighlighter
    }
}

fn owner(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<PsiNode<RsNode>> {
    todo!()
}
