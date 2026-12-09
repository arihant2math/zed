//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddGenericArguments.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::ext::{AnyRsGenericDeclaration, AnyRsMethodOrPath};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsPath, RsTypeArgumentList};
use rover_syntax::red::SyntaxElement;
use rover_syntax::generated::SyntaxKind;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds placeholders for the missing generic arguments of a path or method call and lets the
/// user edit them.
#[derive(Debug, Clone)]
pub struct AddGenericArguments {
    declaration: AnyRsGenericDeclaration,
    element: AnyRsMethodOrPath,
    arguments_name: &'static str,
}

impl AddGenericArguments {
    pub fn new(
        db: &RoverDb,
        declaration: AnyRsGenericDeclaration,
        element: AnyRsMethodOrPath,
    ) -> AddGenericArguments {
        let arguments_name = AddGenericArguments::arguments_name(db, &declaration);
        AddGenericArguments {
            declaration,
            element,
            arguments_name,
        }
    }

    /// What the missing arguments are called: type, const or generic arguments.
    fn arguments_name(db: &RoverDb, declaration: &AnyRsGenericDeclaration) -> &'static str {
        todo!()
    }
}

impl RsQuickFixBase for AddGenericArguments {
    type Element = AnyRsMethodOrPath;

    fn element(&self) -> &AnyRsMethodOrPath {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.missing.generic.arguments", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.missing", &[&self.arguments_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsMethodOrPath) {
        todo!()
    }
}

/// Adds placeholders named after the parameters for the missing required generic arguments of
/// `path_or_method_call` and returns the inserted arguments; `None` if none are missing.
pub fn insert_generic_arguments_if_needed(
    ctx: &mut ActionContext<'_>,
    path_or_method_call: &AnyRsMethodOrPath,
) -> Option<Vec<AnyRsElement>> {
    todo!()
}

pub trait AddGenericArgumentsRsPathExt {
    /// Adds `<>` after the name of the path and returns it.
    fn add_empty_type_arguments(
        &self,
        ctx: &mut ActionContext<'_>,
        factory: &RsPsiFactory,
    ) -> Option<PsiNode<RsTypeArgumentList>>;
}

impl AddGenericArgumentsRsPathExt for PsiNode<RsPath> {
    fn add_empty_type_arguments(
        &self,
        ctx: &mut ActionContext<'_>,
        factory: &RsPsiFactory,
    ) -> Option<PsiNode<RsTypeArgumentList>> {
        todo!()
    }
}

pub trait AddGenericArgumentsRsTypeArgumentListExt {
    /// Adds `elements` after `anchor`, separated by commas, and returns the inserted elements:
    /// `Foo<A>` with `[B, C]` becomes `Foo<A, B, C>`.
    fn add_elements<T: AstNode>(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: Vec<T>,
        anchor: &SyntaxElement,
        factory: &RsPsiFactory,
    ) -> Vec<PsiNode<T>>;
}

impl AddGenericArgumentsRsTypeArgumentListExt for PsiNode<RsTypeArgumentList> {
    fn add_elements<T: AstNode>(
        &self,
        ctx: &mut ActionContext<'_>,
        elements: Vec<T>,
        anchor: &SyntaxElement,
        factory: &RsPsiFactory,
    ) -> Vec<PsiNode<T>> {
        todo!()
    }
}

fn is_comma(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::COMMA.raw()
}
