//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsNamingInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsConstant, RsEnumItem, RsEnumVariant, RsFunction, RsLifetimeParameter, RsMacro, RsModDeclItem,
    RsModItem, RsNamedFieldDecl, RsPatBinding, RsStructItem, RsTraitItem, RsTypeAlias,
    RsTypeParameter,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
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
        todo!()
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
    todo!()
}

fn check_snake_case_name(name: &str) -> Option<String> {
    todo!()
}

fn check_upper_case_name(name: &str) -> Option<String> {
    todo!()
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
        todo!()
    }

    fn is_camel_case(&self) -> bool {
        todo!()
    }

    fn to_snake_case(&self, upper: bool) -> String {
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
    }

    fn visit_mod_item(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsModItem>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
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
        todo!()
    }
}

naming_inspection!(
    RsVariableNamingInspection, "RsVariableNaming", SnakeCase, "Variable", "Variable",
    lint: default,
    [RsPatBinding => visit_pat_binding]
);
