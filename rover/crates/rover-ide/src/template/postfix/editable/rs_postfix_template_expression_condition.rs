//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/editable/RsPostfixTemplateExpressionCondition.kt

use std::collections::BTreeMap;

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;

/// The serialized form of a template setting, IntelliJ's JDOM `Element`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SettingsElement {
    attributes: BTreeMap<String, String>,
}

impl SettingsElement {
    pub fn new() -> SettingsElement {
        SettingsElement::default()
    }

    pub fn attribute_value(&self, name: &str) -> Option<&str> {
        self.attributes.get(name).map(String::as_str)
    }

    pub fn set_attribute(&mut self, name: &str, value: &str) {
        self.attributes.insert(name.to_owned(), value.to_owned());
    }
}

/// A condition on the expression a postfix template is applied to, IntelliJ's
/// `PostfixTemplateExpressionCondition`.
pub trait PostfixTemplateExpressionCondition<T> {
    const ID_ATTR: &'static str = "id";

    fn value(&self, db: &RoverDb, element: &T) -> bool;

    fn presentable_name(&self) -> String;

    fn id(&self) -> String;

    fn serialize_to(&self, element: &mut SettingsElement) {
        element.set_attribute(Self::ID_ATTR, &self.id());
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsPostfixTemplateExpressionCondition {
    expression_type: Type,
    user_entered_type_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Type {
    Ref,
    Slice,
    Bool,
    Number,
    Adt,
    Array,
    Tuple,
    Unit,
    UserEntered,
}

impl Type {
    pub const ALL: [Type; 9] = [
        Type::Ref,
        Type::Slice,
        Type::Bool,
        Type::Number,
        Type::Adt,
        Type::Array,
        Type::Tuple,
        Type::Unit,
        Type::UserEntered,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Type::Ref => "Ref",
            Type::Slice => "Slice",
            Type::Bool => "Bool",
            Type::Number => "Number",
            Type::Adt => "ADT",
            Type::Array => "Array",
            Type::Tuple => "Tuple",
            Type::Unit => "Unit",
            Type::UserEntered => "UserEntered",
        }
    }
}

impl RsPostfixTemplateExpressionCondition {
    pub const USER_ENTERED_TYPE_NAME_ATTRIBUTE: &'static str = "Aetna";

    pub fn new(
        expression_type: Type,
        user_entered_type_name: &str,
    ) -> RsPostfixTemplateExpressionCondition {
        RsPostfixTemplateExpressionCondition {
            expression_type,
            user_entered_type_name: user_entered_type_name.to_owned(),
        }
    }

    pub fn expression_type(&self) -> Type {
        self.expression_type
    }

    pub fn user_entered_type_name(&self) -> &str {
        &self.user_entered_type_name
    }

    pub fn read_external(
        condition: &SettingsElement,
    ) -> Option<RsPostfixTemplateExpressionCondition> {
        let id = condition.attribute_value(
            <Self as PostfixTemplateExpressionCondition<PsiNode<RsExpr>>>::ID_ATTR,
        );
        let external_type = Type::ALL.into_iter().find(|it| id == Some(it.id()))?;

        if external_type == Type::UserEntered {
            let user_type_name = condition
                .attribute_value(Self::USER_ENTERED_TYPE_NAME_ATTRIBUTE)
                .filter(|it| !it.is_empty())?;
            Some(RsPostfixTemplateExpressionCondition::new(
                external_type,
                user_type_name,
            ))
        } else {
            Some(RsPostfixTemplateExpressionCondition::new(external_type, ""))
        }
    }

    fn without_type_parameters(text: &str) -> String {
        let mut result = String::with_capacity(text.len());
        let mut depth = 0_i32;
        for ch in text.chars() {
            match ch {
                '<' => depth += 1,
                '>' => depth -= 1,
                _ if depth == 0 => result.push(ch),
                _ => {}
            }
        }
        result
    }

    fn is_user_entered_type(&self, db: &RoverDb, element: &PsiNode<RsExpr>) -> bool {
        todo!()
    }
}

impl PostfixTemplateExpressionCondition<PsiNode<RsExpr>> for RsPostfixTemplateExpressionCondition {
    fn value(&self, db: &RoverDb, element: &PsiNode<RsExpr>) -> bool {
        todo!()
    }

    fn presentable_name(&self) -> String {
        match self.expression_type {
            Type::UserEntered => RsBundle::message("type.0", &[&self.user_entered_type_name]),
            _ => self.expression_type.id().to_owned(),
        }
    }

    fn id(&self) -> String {
        self.expression_type.id().to_owned()
    }

    fn serialize_to(&self, element: &mut SettingsElement) {
        element.set_attribute(
            <Self as PostfixTemplateExpressionCondition<PsiNode<RsExpr>>>::ID_ATTR,
            self.expression_type.id(),
        );
        element.set_attribute(
            Self::USER_ENTERED_TYPE_NAME_ATTRIBUTE,
            &self.user_entered_type_name,
        );
    }
}
