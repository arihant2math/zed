//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsNamingInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    RsAbstractableExt, RsAbstractableOwner, RsConstantExt, RsConstantKind, RsFunctionExt,
    RsPatBindingExt,
};
use rover_core::psi::ext::{RsDocAndAttributeOwnerRsOuterAttributeOwnerExt, RsNameIdentifierOwner};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsConstant, RsEnumItem, RsEnumVariant, RsFunction, RsLifetimeParameter, RsMacro, RsModDeclItem,
    RsModItem, RsNamedFieldDecl, RsPat, RsPatBinding, RsStructItem, RsTraitItem, RsTypeAlias,
    RsTypeParameter,
};
use rover_syntax::literal::unescaped_text;
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::fixes::rename_fix::RenameFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{
    RsLintInspection, is_lint_inspection_suppressed_for, node_of,
};

/// A naming convention inspection: checks names and registers problems for the names that
/// violate the convention.
pub trait RsNamingInspection: RsLintInspection {
    /// The kind of the checked elements used in problem descriptions, e.g. `Type`.
    fn element_type(&self) -> &'static str;

    /// The name of the convention used in problem descriptions, e.g. `a camel`.
    fn style_name(&self) -> &'static str;

    /// The kind of the checked elements used in the name of the inspection, e.g. `Enum`.
    fn element_title(&self) -> &'static str {
        self.element_type()
    }

    /// Suggests how to rename `name` according to the naming convention. Returns `None` if
    /// `name` matches the convention.
    fn check_name(&self, name: &str) -> Option<String>;

    /// Reports the identifier `id` if its name violates the convention, with a rename fix on the
    /// named element if `fix` is set.
    fn inspect(
        &self,
        db: &RoverDb,
        id: Option<&SyntaxToken>,
        holder: &mut RsProblemsHolder<'_>,
        fix: bool,
    ) where
        Self: Sized,
    {
        let Some(id) = id else { return };
        let Some(parent) = id.parent().map(|parent| PsiNode::new(RsNode::from(parent))) else {
            return;
        };
        if self.is_suppressed_for(db, &parent) {
            return;
        }
        let name = unescaped_text(&id.clone().into());
        let Some(suggested_name) = self.check_name(&name) else {
            return;
        };

        let mut fixes: Vec<Box<dyn LocalQuickFix>> = Vec::new();
        if fix {
            if let Some(named) = AnyRsNamedElement::from_psi_node(parent.clone()) {
                let fix_name = RenameFix::default_fix_name(&suggested_name);
                fixes.push(Box::new(RenameFix::new(
                    named,
                    suggested_name.clone(),
                    fix_name,
                )));
            }
        }

        let Some(range_in_element) = id.text_range().relative_to(parent.text_range()) else {
            return;
        };
        let message = RsBundle::message(
            "inspection.message.should.have.case.name.such.as",
            &[
                &self.element_type(),
                &name,
                &self.style_name(),
                &suggested_name,
            ],
        );
        self.register_lint_problem_with_range_in_element(
            db,
            holder,
            &parent,
            message,
            range_in_element,
            RsLintHighlightingType::DEFAULT,
            fixes,
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NamingStyle {
    CamelCase,
    SnakeCase,
    UpperCase,
}

impl NamingStyle {
    fn style_name(self) -> &'static str {
        match self {
            NamingStyle::CamelCase => "a camel",
            NamingStyle::SnakeCase => "a snake",
            NamingStyle::UpperCase => "an upper",
        }
    }

    fn lint(self) -> RsLint {
        match self {
            NamingStyle::CamelCase => RsLint::NonCamelCaseTypes,
            NamingStyle::SnakeCase => RsLint::NonSnakeCase,
            NamingStyle::UpperCase => RsLint::NonUpperCaseGlobals,
        }
    }

    fn check_name(self, name: &str) -> Option<String> {
        match self {
            NamingStyle::CamelCase => check_camel_case_name(name),
            NamingStyle::SnakeCase => check_snake_case_name(name),
            NamingStyle::UpperCase => check_upper_case_name(name),
        }
    }
}

fn check_camel_case_name(name: &str) -> Option<String> {
    let trimmed = name.trim_matches('_');
    if trimmed.is_camel_case() {
        None
    } else if trimmed.is_empty() {
        Some("CamelCase".to_owned())
    } else {
        let result = name.to_camel_case();
        Some(if result.is_empty() {
            "CamelCase".to_owned()
        } else {
            result
        })
    }
}

fn check_snake_case_name(name: &str) -> Option<String> {
    let trimmed = name.trim_matches('_');
    // Some characters don't have case so we can't use `is_lowercase` here
    if !trimmed.is_empty() && !trimmed.chars().any(char::is_uppercase) {
        None
    } else if trimmed.is_empty() {
        Some("snake_case".to_owned())
    } else {
        Some(name.to_snake_case(false))
    }
}

fn check_upper_case_name(name: &str) -> Option<String> {
    let trimmed = name.trim_matches('_');
    if !trimmed.is_empty() && !trimmed.chars().any(char::is_lowercase) {
        None
    } else if trimmed.is_empty() {
        Some("UPPER_CASE".to_owned())
    } else {
        Some(name.to_snake_case(true))
    }
}

fn naming_display_name(element_title: &str) -> String {
    RsBundle::message("0.naming.convention", &[&element_title])
}

/// Checks if the name is CamelCase.
#[derive(Debug, Clone, Copy)]
pub struct RsCamelCaseNamingInspection {
    element_type: &'static str,
    element_title: &'static str,
}

impl RsCamelCaseNamingInspection {
    pub fn new(
        element_type: &'static str,
        element_title: &'static str,
    ) -> RsCamelCaseNamingInspection {
        RsCamelCaseNamingInspection {
            element_type,
            element_title,
        }
    }
}

/// Checks if the name is snake_case.
#[derive(Debug, Clone, Copy)]
pub struct RsSnakeCaseNamingInspection {
    element_type: &'static str,
}

impl RsSnakeCaseNamingInspection {
    pub fn new(element_type: &'static str) -> RsSnakeCaseNamingInspection {
        RsSnakeCaseNamingInspection { element_type }
    }
}

/// Checks if the name is UPPER_CASE.
#[derive(Debug, Clone, Copy)]
pub struct RsUpperCaseNamingInspection {
    element_type: &'static str,
}

impl RsUpperCaseNamingInspection {
    pub fn new(element_type: &'static str) -> RsUpperCaseNamingInspection {
        RsUpperCaseNamingInspection { element_type }
    }
}

macro_rules! style_naming_inspection {
    ($name:ident, $short_name:literal, $style:ident, title: $title:ident) => {
        impl RsLocalInspectionTool for $name {
            fn short_name(&self) -> &'static str {
                $short_name
            }

            fn display_name(&self) -> String {
                naming_display_name(self.element_title())
            }

            fn is_syntax_only(&self) -> bool {
                true
            }

            fn visit(
                &self,
                _db: &RoverDb,
                _element: &SyntaxElement,
                _holder: &mut RsProblemsHolder<'_>,
            ) {
            }
        }

        impl RsLintInspection for $name {
            fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
                Some(NamingStyle::$style.lint())
            }
        }

        impl RsNamingInspection for $name {
            fn element_type(&self) -> &'static str {
                self.element_type
            }

            fn style_name(&self) -> &'static str {
                NamingStyle::$style.style_name()
            }

            fn element_title(&self) -> &'static str {
                self.$title
            }

            fn check_name(&self, name: &str) -> Option<String> {
                NamingStyle::$style.check_name(name)
            }
        }
    };
}

style_naming_inspection!(RsCamelCaseNamingInspection, "RsCamelCaseNaming", CamelCase, title: element_title);
style_naming_inspection!(RsSnakeCaseNamingInspection, "RsSnakeCaseNaming", SnakeCase, title: element_type);
style_naming_inspection!(RsUpperCaseNamingInspection, "RsUpperCaseNaming", UpperCase, title: element_type);

/// Extensions of names used by the naming conventions.
pub trait RsNamingInspectionStringExt {
    fn to_camel_case(&self) -> String;

    fn is_camel_case(&self) -> bool;

    fn to_snake_case(&self, upper: bool) -> String;
}

impl RsNamingInspectionStringExt for str {
    fn to_camel_case(&self) -> String {
        let mut result = String::with_capacity(self.len());
        let mut was_underscore = true;
        let mut start_word = true;
        for char in self.chars() {
            if char == '_' {
                was_underscore = true;
            } else if was_underscore || start_word && can_start_word(char) {
                result.extend(char.to_uppercase());
                was_underscore = false;
                start_word = false;
            } else {
                start_word = char.is_lowercase();
                result.extend(char.to_lowercase());
            }
        }
        result
    }

    fn is_camel_case(&self) -> bool {
        let Some(first) = self.chars().next() else {
            return false;
        };
        !first.is_lowercase()
            && !self.contains("__")
            && !self
                .chars()
                .zip(self.chars().skip(1))
                .any(|(fst, snd)| (fst.has_case() && snd == '_') || (snd.has_case() && fst == '_'))
    }

    fn to_snake_case(&self, upper: bool) -> String {
        // 3 is a reasonable margin for growth when `_`s are added
        let mut result = String::with_capacity(self.len() + 3);
        let prefix_len = self
            .find(|char| char != '_' && char != '\'')
            .unwrap_or(self.len());
        result.push_str(&self[..prefix_len]);
        let mut first_part = true;
        for part in self[prefix_len..].split('_') {
            if part.is_empty() {
                continue;
            }
            if !first_part {
                result.push('_');
            }
            first_part = false;
            let mut new_word = false;
            let mut first_word = true;
            for char in part.chars() {
                new_word = if new_word && char.is_uppercase() {
                    if !first_word {
                        result.push('_');
                    }
                    false
                } else {
                    char.is_lowercase()
                };
                result.push(if upper {
                    uppercase_char(char)
                } else {
                    lowercase_char(char)
                });
                first_word = false;
            }
        }
        result
    }
}

/// The single-character uppercase mapping of `char`, the char itself if it maps to several.
fn uppercase_char(char: char) -> char {
    let mut mapped = char.to_uppercase();
    match (mapped.next(), mapped.next()) {
        (Some(upper), None) => upper,
        _ => char,
    }
}

/// The single-character lowercase mapping of `char`, the char itself if it maps to several.
fn lowercase_char(char: char) -> char {
    let mut mapped = char.to_lowercase();
    match (mapped.next(), mapped.next()) {
        (Some(lower), None) => lower,
        _ => char,
    }
}

pub trait RsNamingInspectionCharExt {
    fn has_case(&self) -> bool;
}

impl RsNamingInspectionCharExt for char {
    fn has_case(&self) -> bool {
        self.is_lowercase() || self.is_uppercase()
    }
}

fn can_start_word(char: char) -> bool {
    char.is_uppercase() || char.is_numeric()
}

/// Implements an inspection checking the names of `$element_type` elements against a naming
/// style; `$node => $visit` dispatches the visited nodes to the inherent visit methods.
macro_rules! naming_inspection {
    (
        $name:ident, $short_name:literal, $style:ident, $element_type:literal, $element_title:literal,
        lint: $lint:tt,
        [$($node:ty => $visit:ident),+ $(,)?]
    ) => {
        impl RsLocalInspectionTool for $name {
            fn short_name(&self) -> &'static str {
                $short_name
            }

            fn display_name(&self) -> String {
                naming_display_name(self.element_title())
            }

            fn is_syntax_only(&self) -> bool {
                true
            }

            fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
                $(
                    if let Some(node) = node_of::<$node>(element) {
                        self.$visit(db, &node, holder);
                    }
                )+
            }
        }

        naming_inspection!(@lint $name, $style, $lint);

        impl RsNamingInspection for $name {
            fn element_type(&self) -> &'static str {
                $element_type
            }

            fn style_name(&self) -> &'static str {
                NamingStyle::$style.style_name()
            }

            fn element_title(&self) -> &'static str {
                $element_title
            }

            fn check_name(&self, name: &str) -> Option<String> {
                NamingStyle::$style.check_name(name)
            }
        }
    };
    (@lint $name:ident, $style:ident, default) => {
        impl RsLintInspection for $name {
            fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
                Some(NamingStyle::$style.lint())
            }
        }
    };
    (@lint $name:ident, $style:ident, custom) => {};
}

#[derive(Debug, Default, Clone, Copy)]
pub struct RsArgumentNamingInspection;

impl RsArgumentNamingInspection {
    fn visit_pat_binding(
        &self,
        db: &RoverDb,
        el: &PsiNode<RsPatBinding>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let is_parameter = el
            .parent(db)
            .and_then(|parent| parent.parent(db))
            .is_some_and(|it| it.kind() == SyntaxKind::VALUE_PARAMETER);
        if is_parameter {
            self.inspect(db, el.syntax_node(db).identifier().as_ref(), holder, true);
        }
    }
}

naming_inspection!(
    RsArgumentNamingInspection, "RsArgumentNaming", SnakeCase, "Argument", "Argument",
    lint: default,
    [RsPatBinding => visit_pat_binding]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsConstNamingInspection;

impl RsConstNamingInspection {
    fn visit_constant(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsConstant>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if o.constant_kind(db) == RsConstantKind::Const {
            self.inspect(db, o.syntax_node(db).identifier().as_ref(), holder, true);
        }
    }
}

naming_inspection!(
    RsConstNamingInspection, "RsConstNaming", UpperCase, "Constant", "Constant",
    lint: default,
    [RsConstant => visit_constant]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsStaticConstNamingInspection;

impl RsStaticConstNamingInspection {
    fn visit_constant(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsConstant>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if o.constant_kind(db) != RsConstantKind::Const
            && matches!(o.owner(db), RsAbstractableOwner::Free)
        {
            self.inspect(db, o.syntax_node(db).identifier().as_ref(), holder, true);
        }
    }
}

naming_inspection!(
    RsStaticConstNamingInspection, "RsStaticConstNaming", UpperCase, "Static constant", "Static constant",
    lint: default,
    [RsConstant => visit_constant]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsEnumNamingInspection;

impl RsEnumNamingInspection {
    fn visit_enum_item(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsEnumItem>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        self.inspect(db, o.syntax_node(db).identifier().as_ref(), holder, true);
    }
}

naming_inspection!(
    RsEnumNamingInspection, "RsEnumNaming", CamelCase, "Type", "Enum",
    lint: default,
    [RsEnumItem => visit_enum_item]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsEnumVariantNamingInspection;

impl RsEnumVariantNamingInspection {
    fn visit_enum_variant(
        &self,
        db: &RoverDb,
        el: &PsiNode<RsEnumVariant>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        self.inspect(db, el.syntax_node(db).identifier().as_ref(), holder, true);
    }
}

naming_inspection!(
    RsEnumVariantNamingInspection, "RsEnumVariantNaming", CamelCase, "Enum variant", "Enum variant",
    lint: default,
    [RsEnumVariant => visit_enum_variant]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsFunctionNamingInspection;

impl RsFunctionNamingInspection {
    fn visit_function(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsFunction>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if matches!(o.owner(db), RsAbstractableOwner::Free) {
            self.inspect(db, o.syntax_node(db).identifier().as_ref(), holder, true);
        }
    }
}

naming_inspection!(
    RsFunctionNamingInspection, "RsFunctionNaming", SnakeCase, "Function", "Function",
    lint: custom,
    [RsFunction => visit_function]
);

impl RsLintInspection for RsFunctionNamingInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::NonSnakeCase)
    }

    /// Names of `#[no_mangle]` extern functions are dictated by the foreign code.
    fn is_suppressed_for(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> bool {
        if is_lint_inspection_suppressed_for(self, db, element) {
            return true;
        }
        let Some(function) = element.cast::<RsFunction>() else {
            return false;
        };
        function.is_actually_extern(db) && function.find_outer_attr(db, "no_mangle").is_some()
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct RsMethodNamingInspection;

impl RsMethodNamingInspection {
    fn visit_function(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsFunction>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if matches!(
            o.owner(db),
            RsAbstractableOwner::Trait(_) | RsAbstractableOwner::Impl { .. }
        ) {
            self.inspect(db, o.syntax_node(db).identifier().as_ref(), holder, true);
        }
    }
}

naming_inspection!(
    RsMethodNamingInspection, "RsMethodNaming", SnakeCase, "Method", "Method",
    lint: default,
    [RsFunction => visit_function]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsLifetimeNamingInspection;

impl RsLifetimeNamingInspection {
    fn visit_lifetime_parameter(
        &self,
        db: &RoverDb,
        el: &PsiNode<RsLifetimeParameter>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        self.inspect(
            db,
            el.syntax_node(db).quote_identifier().as_ref(),
            holder,
            true,
        );
    }
}

naming_inspection!(
    RsLifetimeNamingInspection, "RsLifetimeNaming", SnakeCase, "Lifetime", "Lifetime",
    lint: default,
    [RsLifetimeParameter => visit_lifetime_parameter]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsMacroNamingInspection;

impl RsMacroNamingInspection {
    fn visit_macro(&self, db: &RoverDb, o: &PsiNode<RsMacro>, holder: &mut RsProblemsHolder<'_>) {
        self.inspect(db, o.name_identifier(db).as_ref(), holder, true);
    }
}

naming_inspection!(
    RsMacroNamingInspection, "RsMacroNaming", SnakeCase, "Macro", "Macro",
    lint: default,
    [RsMacro => visit_macro]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsModuleNamingInspection;

impl RsModuleNamingInspection {
    fn visit_mod_decl_item(
        &self,
        db: &RoverDb,
        el: &PsiNode<RsModDeclItem>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        self.inspect(db, el.syntax_node(db).identifier().as_ref(), holder, true);
    }

    fn visit_mod_item(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsModItem>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        self.inspect(db, o.syntax_node(db).identifier().as_ref(), holder, true);
    }
}

naming_inspection!(
    RsModuleNamingInspection, "RsModuleNaming", SnakeCase, "Module", "Module",
    lint: default,
    [RsModDeclItem => visit_mod_decl_item, RsModItem => visit_mod_item]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsStructNamingInspection;

impl RsStructNamingInspection {
    fn visit_struct_item(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsStructItem>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        self.inspect(db, o.syntax_node(db).identifier().as_ref(), holder, true);
    }
}

naming_inspection!(
    RsStructNamingInspection, "RsStructNaming", CamelCase, "Type", "Struct",
    lint: default,
    [RsStructItem => visit_struct_item]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsFieldNamingInspection;

impl RsFieldNamingInspection {
    fn visit_named_field_decl(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsNamedFieldDecl>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        self.inspect(db, o.syntax_node(db).identifier().as_ref(), holder, true);
    }
}

naming_inspection!(
    RsFieldNamingInspection, "RsFieldNaming", SnakeCase, "Field", "Field",
    lint: default,
    [RsNamedFieldDecl => visit_named_field_decl]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsTraitNamingInspection;

impl RsTraitNamingInspection {
    fn visit_trait_item(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsTraitItem>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        self.inspect(db, o.syntax_node(db).identifier().as_ref(), holder, true);
    }
}

naming_inspection!(
    RsTraitNamingInspection, "RsTraitNaming", CamelCase, "Trait", "Trait",
    lint: default,
    [RsTraitItem => visit_trait_item]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsTypeAliasNamingInspection;

impl RsTypeAliasNamingInspection {
    fn visit_type_alias(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsTypeAlias>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if matches!(o.owner(db), RsAbstractableOwner::Free) {
            self.inspect(db, o.syntax_node(db).identifier().as_ref(), holder, true);
        }
    }
}

naming_inspection!(
    RsTypeAliasNamingInspection, "RsTypeAliasNaming", CamelCase, "Type", "Type alias",
    lint: default,
    [RsTypeAlias => visit_type_alias]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsAssocTypeNamingInspection;

impl RsAssocTypeNamingInspection {
    fn visit_type_alias(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsTypeAlias>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if matches!(o.owner(db), RsAbstractableOwner::Trait(_)) {
            self.inspect(db, o.syntax_node(db).identifier().as_ref(), holder, true);
        }
    }
}

naming_inspection!(
    RsAssocTypeNamingInspection, "RsAssocTypeNaming", CamelCase, "Type", "Associated type",
    lint: default,
    [RsTypeAlias => visit_type_alias]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsTypeParameterNamingInspection;

impl RsTypeParameterNamingInspection {
    fn visit_type_parameter(
        &self,
        db: &RoverDb,
        el: &PsiNode<RsTypeParameter>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        self.inspect(db, el.syntax_node(db).identifier().as_ref(), holder, true);
    }
}

naming_inspection!(
    RsTypeParameterNamingInspection, "RsTypeParameterNaming", CamelCase, "Type parameter", "Type parameter",
    lint: default,
    [RsTypeParameter => visit_type_parameter]
);

#[derive(Debug, Default, Clone, Copy)]
pub struct RsVariableNamingInspection;

impl RsVariableNamingInspection {
    fn visit_pat_binding(
        &self,
        db: &RoverDb,
        el: &PsiNode<RsPatBinding>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if el.is_reference_to_constant(db) {
            return;
        }
        let pattern = el
            .ancestors(db)
            .skip(1)
            .filter_map(|it| it.cast::<RsPat>())
            .last();
        let Some(pattern) = pattern else { return };
        if pattern
            .parent(db)
            .is_some_and(|parent| parent.kind() == SyntaxKind::LET_DECL)
        {
            self.inspect(db, el.syntax_node(db).identifier().as_ref(), holder, true);
        }
    }
}

naming_inspection!(
    RsVariableNamingInspection, "RsVariableNaming", SnakeCase, "Variable", "Variable",
    lint: default,
    [RsPatBinding => visit_pat_binding]
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camel_case() {
        assert_eq!(check_camel_case_name("FooBar"), None);
        assert_eq!(check_camel_case_name("_Foo"), None);
        assert_eq!(check_camel_case_name("foo_bar"), Some("FooBar".to_owned()));
        assert_eq!(check_camel_case_name("__"), Some("CamelCase".to_owned()));
        assert_eq!(check_camel_case_name("Foo_Bar"), Some("FooBar".to_owned()));
    }

    #[test]
    fn snake_case() {
        assert_eq!(check_snake_case_name("foo_bar"), None);
        assert_eq!(check_snake_case_name("_"), Some("snake_case".to_owned()));
        assert_eq!(check_snake_case_name("fooBar"), Some("foo_bar".to_owned()));
        assert_eq!(
            check_snake_case_name("'FooBar"),
            Some("'foo_bar".to_owned())
        );
        assert_eq!(
            check_snake_case_name("__Foo__Bar"),
            Some("__foo_bar".to_owned())
        );
    }

    #[test]
    fn upper_case() {
        assert_eq!(check_upper_case_name("FOO_BAR"), None);
        assert_eq!(check_upper_case_name("__"), Some("UPPER_CASE".to_owned()));
        assert_eq!(check_upper_case_name("fooBar"), Some("FOO_BAR".to_owned()));
    }
}
