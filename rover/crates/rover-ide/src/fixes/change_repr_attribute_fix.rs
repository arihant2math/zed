//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ChangeReprAttributeFix.kt

use rover_base::bundle::RsBundle;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode};
use rover_core::psi::ext::{RsDocAndAttributeOwnerExt, RsElementExt, RsNamedElement};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::{Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsEnumItem, RsExpr};
use rover_syntax::red::SyntaxNode;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Changes the representation of an enum to the integer type of a discriminant:
///
/// ```text
/// enum Foo {
///     FooVariant = 1u16 // Error: expected `isize`, found `u16`
/// }
/// ```
///
/// becomes
///
/// ```text
/// #[repr(u16)]
/// enum Foo {
///     FooVariant = 1u16
/// }
/// ```
#[derive(Debug, Clone)]
pub struct ChangeReprAttributeFix {
    element: AnyRsElement,
    actual_ty: String,
    text: String,
}

impl ChangeReprAttributeFix {
    pub fn new(
        element: AnyRsElement,
        enum_name: &str,
        actual_ty: String,
    ) -> ChangeReprAttributeFix {
        let text = RsBundle::message(
            "intention.name.change.representation.enum.to.repr",
            &[&enum_name, &actual_ty],
        );
        ChangeReprAttributeFix {
            element,
            actual_ty,
            text,
        }
    }

    /// The enum whose discriminant `element` is.
    fn find_enum_owner(db: &RoverDb, element: &AnyRsElement) -> Option<PsiNode<RsEnumItem>> {
        let psi = element.psi();
        if !RsExpr::can_cast(psi.raw_kind())
            || psi.context(db)?.kind() != SyntaxKind::VARIANT_DISCRIMINANT
        {
            return None;
        }
        psi.context_strict(db)
    }

    /// The fix for `element`, a discriminant of a workspace enum, if `actual_ty` is an integer
    /// type.
    pub fn create_if_compatible(
        db: &RoverDb,
        element: &AnyRsElement,
        actual_ty: &Ty,
    ) -> Option<ChangeReprAttributeFix> {
        if element.containing_crate(db).origin() != PackageOrigin::Workspace {
            return None;
        }
        let TyKind::Integer(integer, _) = actual_ty.kind() else {
            return None;
        };
        let enum_owner = ChangeReprAttributeFix::find_enum_owner(db, element)?;
        let enum_name = enum_owner.name(db).unwrap_or_default();
        Some(ChangeReprAttributeFix::new(
            element.clone(),
            &enum_name,
            integer.name().to_owned(),
        ))
    }
}

impl RsQuickFixBase for ChangeReprAttributeFix {
    type Element = AnyRsElement;

    fn element(&self) -> &AnyRsElement {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.change.repr.attribute", &[])
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsElement) {
        let db = ctx.db;
        let Some(owner) = ChangeReprAttributeFix::find_enum_owner(db, element) else {
            return;
        };
        let repr_attributes = owner.query_attributes(db).repr_attributes(db);
        let factory = RsPsiFactory::new();
        let new_outer_attribute = factory.create_outer_attr(&format!("repr({})", self.actual_ty));
        let owner_syntax = owner.syntax(db);
        let mut editor = SyntaxEditor::new(owner_syntax.clone());
        match repr_attributes.as_slice() {
            [] => {
                let Some(first_child) = owner_syntax.first_child_or_token() else {
                    return;
                };
                let separator =
                    factory.create_whitespace(&separator_after_attribute(&owner_syntax));
                editor.insert_all_before(
                    first_child,
                    vec![
                        new_outer_attribute.syntax().clone().into(),
                        separator.into(),
                    ],
                );
            }
            [repr_attribute] => {
                let Some(new_meta_item) = new_outer_attribute.meta_item() else {
                    return;
                };
                editor.replace(repr_attribute.syntax(db), new_meta_item.syntax().clone());
            }
            // multiple `#[repr(...)]` attributes are disallowed by the `conflicting_repr_hints` hard lint
            _ => return,
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot change the representation of the enum: {error}");
        }
    }
}

/// The whitespace between an attribute added in front of `item` and the item: a line break at
/// the indentation of `item` if it starts its line, a space otherwise.
fn separator_after_attribute(item: &SyntaxNode) -> String {
    let text = item.root().text();
    let start = usize::from(item.text_range().start()).min(text.len());
    let line_start = text[..start].rfind('\n').map_or(0, |it| it + 1);
    let indent = &text[line_start..start];
    if indent.chars().all(|it| it == ' ' || it == '\t') {
        format!("\n{indent}")
    } else {
        " ".to_owned()
    }
}
