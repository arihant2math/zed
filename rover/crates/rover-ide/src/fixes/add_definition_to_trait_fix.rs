//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddDefinitionToTraitFix.kt

use rover_base::bundle::RsBundle;
use rover_core::import::rs_import_helper::RsImportHelper;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode};
use rover_core::psi::ext::*;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsImplItem, RsPath, RsPathType, RsTraitItem, RsTraitRef};
use rover_syntax::red::{Direction, SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::refactoring::extract_trait::rs_extract_trait_processor::make_abstract;
use crate::utils::import::ImportUtilsImportCandidateExt;

const INDENT: &str = "    ";

/// Adds the declaration of a member of a trait impl that the trait lacks to the trait.
#[derive(Debug, Clone)]
pub struct AddDefinitionToTraitFix {
    member: AnyRsAbstractable,
}

impl AddDefinitionToTraitFix {
    fn new(member: AnyRsAbstractable) -> AddDefinitionToTraitFix {
        AddDefinitionToTraitFix { member }
    }

    /// The fix for `member` of a trait impl if the trait reference and the member do not
    /// mention concrete types for generic parameters of the trait.
    pub fn create_if_compatible(
        db: &RoverDb,
        member: &AnyRsAbstractable,
    ) -> Option<AddDefinitionToTraitFix> {
        let impl_ = containing_impl(db, member)?;
        let trait_ref = impl_.trait_ref(db)?;
        if !AddDefinitionToTraitFix::check_trait_ref(db, &trait_ref) {
            return None;
        }
        if !AddDefinitionToTraitFix::check_member(db, member) {
            return None;
        }
        Some(AddDefinitionToTraitFix::new(member.clone()))
    }

    /// The trait member after which to insert the declaration of `member` if the members of
    /// the impl and of the trait are in the same order; `None` to append it.
    fn find_anchor(
        &self,
        db: &RoverDb,
        impl_: &PsiNode<RsImplItem>,
        trait_: &PsiNode<RsTraitItem>,
        member: &AnyRsAbstractable,
    ) -> Option<AnyRsAbstractable> {
        let trait_members = trait_.explicit_members(db);
        let mapping: Vec<(AnyRsAbstractable, Option<AnyRsAbstractable>)> = impl_
            .explicit_members(db)
            .into_iter()
            .map(|impl_member| {
                let trait_member = trait_members
                    .iter()
                    .find(|trait_member| {
                        impl_member.kind() == trait_member.kind()
                            && impl_member.name(db) == trait_member.name(db)
                    })
                    .cloned();
                (impl_member, trait_member)
            })
            .collect();
        let mapped_members: Vec<&AnyRsAbstractable> = mapping
            .iter()
            .filter_map(|(_, trait_member)| trait_member.as_ref())
            .collect();
        let are_members_in_order = mapped_members.len() == trait_members.len()
            && mapped_members
                .iter()
                .zip(&trait_members)
                .all(|(a, b)| *a == b);
        if !are_members_in_order {
            return None;
        }

        mapping
            .into_iter()
            .take_while(|(impl_member, _)| impl_member != member)
            .filter_map(|(_, trait_member)| trait_member)
            .last()
    }

    /// Whether the generic arguments of `trait_ref` are all lifetimes or generic parameters:
    /// `impl Trait<T> for ...` is fine, `impl Trait<i32> for ...` is not.
    fn check_trait_ref(db: &RoverDb, trait_ref: &PsiNode<RsTraitRef>) -> bool {
        let Some(type_argument_list) = trait_ref
            .path(db)
            .and_then(|path| path.type_argument_list(db))
        else {
            return true;
        };
        type_argument_list
            .stub_children_of_type::<PsiNode<RsNode>>(db)
            .iter()
            .all(|generic| match generic.kind() {
                SyntaxKind::LIFETIME => true,
                SyntaxKind::PATH_TYPE => generic
                    .cast::<RsPathType>()
                    .and_then(|path_type| path_type.path(db))
                    .is_some_and(|path| AddDefinitionToTraitFix::is_generic(db, &path)),
                _ => false,
            })
    }

    /// Whether the signature of `member` mentions no generic parameter: `type Foo = T` and
    /// `fn foo() { ... T ... }` are fine, `fn foo(_: T)` and `const FOO: T = 0` are not.
    fn check_member(db: &RoverDb, member: &AnyRsAbstractable) -> bool {
        let elements_to_check: Vec<PsiNode<RsNode>> = match member {
            AnyRsAbstractable::TypeAlias(_) => return true,
            AnyRsAbstractable::Function(function) => function
                .value_parameters(db)
                .iter()
                .map(PsiNode::upcast)
                .chain(function.ret_type(db).map(|ret_type| ret_type.upcast()))
                .collect(),
            AnyRsAbstractable::Constant(constant) => constant
                .type_reference(db)
                .map(|type_reference| type_reference.upcast())
                .into_iter()
                .collect(),
        };
        elements_to_check.iter().all(|element| {
            element
                .stub_descendants_of_type::<PsiNode<RsPath>>(db, false)
                .iter()
                .all(|path| {
                    path.has_colon_colon(db) || !AddDefinitionToTraitFix::is_generic(db, path)
                })
        })
    }

    /// Whether `path` resolves to a type or const parameter.
    fn is_generic(db: &RoverDb, path: &PsiNode<RsPath>) -> bool {
        let Some(target) = path
            .reference(db)
            .and_then(|reference| reference.resolve(db))
        else {
            return false;
        };
        matches!(
            target.kind(),
            SyntaxKind::TYPE_PARAMETER | SyntaxKind::CONST_PARAMETER
        )
    }
}

impl RsQuickFixBase for AddDefinitionToTraitFix {
    type Element = AnyRsAbstractable;

    fn element(&self) -> &AnyRsAbstractable {
        &self.member
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.definition.to.trait", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsAbstractable) {
        let db = ctx.db;
        let Some(impl_) = containing_impl(db, element) else {
            return;
        };
        let Some(trait_) = impl_
            .trait_ref(db)
            .and_then(|trait_ref| trait_ref.resolve_to_trait(db))
        else {
            return;
        };

        let factory = RsPsiFactory::new();
        let Some(new_member) = abstract_copy(db, element, &factory) else {
            return;
        };
        let Some(trait_members) = trait_.members(db) else {
            return;
        };
        let Some(rbrace) = trait_members
            .syntax(db)
            .last_child_or_token()
            .filter(|last| last.kind() == SyntaxKind::RBRACE.raw())
        else {
            return;
        };

        let trait_syntax = trait_.syntax(db);
        let base_indent = line_indent(&trait_syntax.clone().into()).unwrap_or_default();
        let anchor: SyntaxElement = match self.find_anchor(db, &impl_, &trait_, element) {
            Some(anchor) => anchor.syntax(db).into(),
            None => {
                let Some(anchor) = rbrace.prev_sibling_or_token().and_then(|prev| {
                    prev.siblings_with_tokens(Direction::Prev)
                        .find(|it| it.kind() != SyntaxKind::WHITE_SPACE.raw())
                }) else {
                    return;
                };
                anchor
            }
        };
        let indent = if anchor.kind() == SyntaxKind::LBRACE.raw() {
            format!("{base_indent}{INDENT}")
        } else {
            line_indent(&anchor).unwrap_or_else(|| format!("{base_indent}{INDENT}"))
        };

        let mut editor = SyntaxEditor::new(trait_syntax);
        let mut inserted: Vec<SyntaxElement> = vec![
            factory.create_whitespace(&format!("\n{indent}")).into(),
            new_member.into(),
        ];
        match anchor.next_sibling_or_token() {
            Some(next) if next.kind() == SyntaxKind::RBRACE.raw() => {
                inserted.push(
                    factory
                        .create_whitespace(&format!("\n{base_indent}"))
                        .into(),
                );
            }
            Some(SyntaxElement::Token(whitespace))
                if whitespace.kind() == SyntaxKind::WHITE_SPACE.raw()
                    && !whitespace.text().contains('\n')
                    && whitespace
                        .next_sibling_or_token()
                        .is_some_and(|it| it.kind() == SyntaxKind::RBRACE.raw()) =>
            {
                editor.replace(
                    whitespace,
                    factory.create_whitespace(&format!("\n{base_indent}")),
                );
            }
            _ => {}
        }
        editor.insert_all_after(anchor, inserted);

        if trait_.containing_mod(db) != impl_.containing_mod(db)
            && let Some(member) = AnyRsElement::from_psi_node(element.psi())
        {
            RsImportHelper::import_type_references_from_element(
                db,
                &trait_,
                &member,
                &mut |candidate| candidate.import(db, &mut editor, &trait_),
            );
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot add the definition to the trait: {error}");
        }
    }
}

fn containing_impl(db: &RoverDb, member: &AnyRsAbstractable) -> Option<PsiNode<RsImplItem>> {
    member.psi().parent(db)?.parent(db)?.cast()
}

/// A copy of `member` that can be a member of a trait.
fn abstract_copy(
    db: &RoverDb,
    member: &AnyRsAbstractable,
    factory: &RsPsiFactory,
) -> Option<SyntaxNode> {
    let copy = SyntaxNode::new_detached(member.syntax(db).green().clone());
    let mut editor = SyntaxEditor::new(copy.clone());
    make_abstract(db, &copy, factory, &mut editor);
    match editor.finish() {
        Ok(edit) => Some(edit.new_root),
        Err(error) => {
            tracing::error!("cannot make the member abstract: {error}");
            None
        }
    }
}

/// The indentation of `element` if it is the first thing on its line.
fn line_indent(element: &SyntaxElement) -> Option<String> {
    match element.prev_sibling_or_token()? {
        SyntaxElement::Token(token) if token.kind() == SyntaxKind::WHITE_SPACE.raw() => token
            .text()
            .rsplit_once('\n')
            .map(|(_, indent)| indent.to_owned()),
        _ => None,
    }
}
