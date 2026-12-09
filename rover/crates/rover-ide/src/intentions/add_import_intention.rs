//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddImportIntention.kt

use std::iter;

use rover_base::bundle::RsBundle;
use rover_core::import::{ImportInfo, LocalImportInfo};
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsElement,
};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsQualifiedNamedElement, PathKind, PathResolveStatus, RsAbstractableExt,
    RsElementExt, RsPathExt, RsReferenceElement, RsReferenceElementBase,
};
use rover_core::resolve::NamespaceRsNamedElementExt;
use rover_core::resolve::ref_::RsReference;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsPath, RsUseItem};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::import::ImportUtilsImportInfoExt;

/// Imports the item a qualified path refers to and shortens all paths to it in the module.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddImportIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AddImportIntentionContext {
    pub path: PsiNode<RsPath>,
    pub needs_import: bool,
    /// The text of the intention, which mentions the path.
    pub text: String,
}

impl RsElementBaseIntentionAction for AddImportIntention {
    type Ctx = AddImportIntentionContext;

    fn text(&self) -> String {
        String::new()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.import", &[])
    }

    fn text_for(&self, ctx: &AddImportIntentionContext) -> String {
        ctx.text.clone()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        _editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddImportIntentionContext> {
        // ignore paths in use items
        if element
            .parent_ancestors()
            .any(|it| RsUseItem::can_cast(it.kind()))
        {
            return None;
        }

        let path = PsiNode::new(element.parent_ancestors().find_map(RsPath::cast)?);
        let importable_path = find_importable_path(db, &path)?;
        if importable_path.path_kind(db) != PathKind::Identifier
            || importable_path.reference(db).is_none()
            || importable_path.resolve_status(db) != PathResolveStatus::Resolved
        {
            return None;
        }

        // ignore paths that cannot be shortened
        importable_path.path(db)?;

        let target = resolve_qualified(db, &importable_path)?;
        let namespace = AnyRsNamedElement::from_psi_node(target.psi())?.namespaces(db);

        // check if the name is already in scope in the same namespace
        let name = importable_path.reference_name(db)?;
        let existing_item = importable_path.find_in_scope(db, &name, namespace);
        let same_reference = existing_item
            .as_ref()
            .is_some_and(|existing| existing.psi() == target.psi());

        // if name exists, but is a different type, exit
        if existing_item.is_some() && !same_reference {
            return None;
        }

        let text = RsBundle::message(
            "intention.name.add.import.for",
            &[&importable_path.text(db).as_str()],
        );
        Some(AddImportIntentionContext {
            needs_import: existing_item.is_none(),
            path: importable_path,
            text,
        })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddImportIntentionContext) {
        let db = ctx.db;
        let path = &applicable.path;

        let Some(target) = resolve_qualified(db, path) else {
            return;
        };
        let mut editor = SyntaxEditor::new(path.syntax(db));
        if applicable.needs_import {
            let use_path = generate_use_path(db, path);
            let import_info = ImportInfo::LocalImportInfo(LocalImportInfo::new(use_path));
            import_info.import(db, &mut editor, path);
        }

        let Some(containing_mod) = path.containing_mod(db) else {
            return;
        };
        let scope = containing_mod.psi();
        let Some(target_element) = AnyRsElement::from_psi_node(target.psi()) else {
            return;
        };
        for reference in target_element.search_references(db, None) {
            let element = reference.element();
            if element.tree_id() != path.tree_id()
                || !scope.is_ancestor_of(db, &element)
                || element.ancestor_strict::<PsiNode<RsUseItem>>(db).is_some()
            {
                continue;
            }
            let Some(path_reference) = PsiNode::<RsPath>::from_psi_node(element.psi()) else {
                continue;
            };
            shorten(db, &mut editor, &path_reference, &target);
        }

        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot add an import: {error}");
        }
    }
}

/// The element `path` resolves to, if it is a qualified named element.
fn resolve_qualified(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<AnyRsQualifiedNamedElement> {
    let resolved = path.reference(db)?.resolve(db)?;
    AnyRsQualifiedNamedElement::from_psi_node(resolved.psi())
}

/// Shortens the path so that it resolves to `target` without any additional qualification.
/// a::b::Foo.shorten(Foo) -> Foo
/// a::b::Foo.shorten(b) -> b::Foo
fn shorten(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    path: &PsiNode<RsPath>,
    target: &AnyRsQualifiedNamedElement,
) {
    let mut path = path.clone();
    loop {
        if resolve_qualified(db, &path).is_some_and(|resolved| resolved == *target) {
            let syntax = path.syntax_node(db);
            if let Some(qualifier) = syntax.path() {
                editor.delete(qualifier.syntax().clone());
            }
            if let Some(coloncolon) = syntax.coloncolon() {
                editor.delete(coloncolon);
            }
            return;
        }
        match path.path(db) {
            Some(qualifier) => path = qualifier,
            None => return,
        }
    }
}

/// Finds the first part of the path that is possibly importable
/// a::b::Struct::function -> a::b::Struct
fn find_importable_path(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<PsiNode<RsPath>> {
    let mut path = path.clone();
    loop {
        if let Some(target) = resolve_qualified(db, &path) {
            let can_be_imported = match &target {
                AnyRsQualifiedNamedElement::StructItem(_)
                | AnyRsQualifiedNamedElement::EnumItem(_)
                | AnyRsQualifiedNamedElement::File(_)
                | AnyRsQualifiedNamedElement::ModItem(_)
                | AnyRsQualifiedNamedElement::TraitAlias(_)
                | AnyRsQualifiedNamedElement::TraitItem(_)
                | AnyRsQualifiedNamedElement::TypeAlias(_)
                | AnyRsQualifiedNamedElement::EnumVariant(_)
                | AnyRsQualifiedNamedElement::Macro(_) => true,
                AnyRsQualifiedNamedElement::Function(_)
                | AnyRsQualifiedNamedElement::Constant(_) => {
                    AnyRsAbstractable::from_psi_node(target.psi())
                        .is_some_and(|abstractable| !abstractable.owner(db).is_impl_or_trait())
                }
                _ => false,
            };
            if can_be_imported {
                return Some(path);
            }
        }
        path = path.path(db)?;
    }
}

fn generate_use_path(db: &RoverDb, path: &PsiNode<RsPath>) -> String {
    let mut names: Vec<String> = iter::successors(Some(path.clone()), |it| it.path(db))
        .map(|it| it.reference_name(db).map(String::from).unwrap_or_default())
        .collect();
    names.reverse();
    names.join("::")
}
