//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsRenameProcessor.kt

use std::fmt;
use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::icons::RsIcon;
use rover_base::ids::FileId;
use rover_base::text::TextRange;
use rover_base::vfs::VfsPath;
use rover_core::macros::RsExpandedElementSyntaxTokenExt;
use rover_core::presentation::{
    ElementDescriptionLocation, RsDescriptionProvider, get_presentation,
};
use rover_core::psi::element::{
    AnyRsElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsFileNode, RsNode,
};
use rover_core::psi::ext::RsElementExt;
use rover_core::psi::ext::{
    AnyRsAbstractable, PsiElementExt, PsiElementSyntaxElementExt, RsAbstractableExt,
    RsAbstractableOwner, RsFunctionExt, RsMod, RsNameIdentifierOwner, RsNamedElement,
    RsReferenceElement, RsReferenceElementBase, RsStructLiteralFieldExt,
};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::psi::rs_psi_impl_util::SearchScope;
use rover_core::resolve::name_resolution::process_local_variables;
use rover_core::resolve::ref_::{RsFormatCaptureReference, RsReference, RsReferenceBase};
use rover_core::stubs::index::rs_modules_index::RsModulesIndex;
use rover_db::RoverDb;
use rover_db::edit::{FileSystemEdit, PsiTransaction, PsiTransactionError};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsExpr, RsFunction, RsMacroBodyIdent, RsMacroBodyQuoteIdent, RsPatBinding, RsPath,
    RsStructLiteralField, RsValueParameter,
};
use rover_syntax::literal::escape_identifier_if_needed;
use rover_syntax::names_validator::is_valid_rust_variable_identifier;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken, TreeOrigin};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;
use rover_syntax::token_set::TokenSet;
use smol_str::SmolStr;

use crate::framework::editor::Editor;
use crate::framework::hints::FileRange;
use crate::framework::refactoring::RefactoringConflict;
use crate::refactoring::file_rename_references::file_rename_reference_edits;

const MOD_RS_FILE: &str = "mod.rs";

/// An element renamed by a rename refactoring: a Rust element (files included), a directory,
/// or the name in a macro call an element was expanded from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RenameTarget {
    Element(AnyRsElement),
    Directory(VfsPath),
    FakeMacroExpansion(RsFakeMacroExpansionRenameablePsiElement),
}

/// The elements renamed together by a rename refactoring with their new names, in the order
/// they were added.
pub type AllRenames = IndexMap<RenameTarget, String>;

/// A usage of a renamed element, IntelliJ's `UsageInfo`.
#[derive(Clone)]
pub struct UsageInfo {
    /// The element containing the usage, `None` if it is gone.
    pub element: Option<AnyRsElement>,
    /// The range of the usage relative to the start of `element`.
    pub range_in_element: Option<TextRange>,
    pub reference: Option<Arc<dyn RsReference>>,
    /// Whether the usage is an occurrence in a comment, a string or a non-code file.
    pub is_non_code_usage: bool,
}

impl UsageInfo {
    pub fn from_reference(db: &RoverDb, reference: Arc<dyn RsReference>) -> UsageInfo {
        UsageInfo {
            element: Some(reference.element()),
            range_in_element: Some(reference.range_in_element(db)),
            reference: Some(reference),
            is_non_code_usage: false,
        }
    }
}

impl fmt::Debug for UsageInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UsageInfo")
            .field("element", &self.element)
            .field("range_in_element", &self.range_in_element)
            .field("has_reference", &self.reference.is_some())
            .field("is_non_code_usage", &self.is_non_code_usage)
            .finish()
    }
}

/// Renames the identifier captured by a format string in place, so that the other parts of the
/// string literal can be renamed as text occurrences too. Format strings can't capture raw
/// identifiers, so the capture is not renamed to a keyword.
fn rename_format_capture(
    transaction: &mut PsiTransaction,
    capture: &RsFormatCaptureReference,
    new_name: &str,
) -> Result<(), PsiTransactionError> {
    if !is_valid_rust_variable_identifier(new_name) {
        return Ok(());
    }
    let Some(file_id) = capture.literal().file_id() else {
        return Ok(());
    };
    transaction.add_file_edit(
        file_id,
        TextEdit::replace(capture.absolute_range(), new_name),
    )?;
    Ok(())
}

/// Renames Rust named elements: keeps struct literal shorthands and field patterns valid,
/// quotes lifetimes and labels, renames trait member implementations and the directories
/// owned by modules along with them, and renames names in macro calls that elements were
/// expanded from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsRenameProcessor;

impl RsRenameProcessor {
    /// The name of `element` in the rename dialog, `module <name>` for module files. `None`
    /// for the default name.
    pub fn full_name(&self, db: &RoverDb, element: &RenameTarget) -> Option<String> {
        let RenameTarget::Element(AnyRsElement::File(file)) = element else {
            return None;
        };
        let mod_name = file.mod_name(db)?;
        Some(format!("module {mod_name}"))
    }

    pub fn can_process_element(&self, element: &RenameTarget) -> bool {
        match element {
            RenameTarget::Element(element) => AnyRsNamedElement::can_cast(element.raw_kind()),
            RenameTarget::FakeMacroExpansion(_) => true,
            RenameTarget::Directory(_) => false,
        }
    }

    /// Reports the local variables, parameters and bindings of the enclosing function that
    /// renaming the binding `element` to `new_name` would clash with.
    pub fn find_existing_name_conflicts(
        &self,
        db: &RoverDb,
        element: &RenameTarget,
        new_name: &str,
        conflicts: &mut Vec<RefactoringConflict>,
    ) {
        let RenameTarget::Element(AnyRsElement::PatBinding(binding)) = element else {
            return;
        };
        let Some(function) = binding.ancestor_strict::<PsiNode<RsFunction>>(db) else {
            return;
        };
        let Some(function_name) = function.name(db) else {
            return;
        };

        let scope = if binding
            .ancestor_strict::<PsiNode<RsValueParameter>>(db)
            .is_some()
        {
            function
                .block(db)
                .and_then(|block| block.syntax_node(db).rbrace())
                .and_then(|rbrace| SyntaxElement::from(rbrace).get_prev_non_comment_sibling())
                .and_then(SyntaxElement::into_node)
                .map(|node| PsiNode::new(RsNode::from(node)))
        } else {
            Some(binding.psi())
        };
        let Some(scope) = scope else {
            return;
        };

        let mut found_conflicts = Vec::new();
        process_local_variables(db, &scope, |it| {
            if it.name(db).as_deref() != Some(new_name) {
                return;
            }
            let type_ = match it.parent(db) {
                Some(parent) if parent.kind() == SyntaxKind::PAT_IDENT => {
                    if it
                        .ancestor_strict::<PsiNode<RsValueParameter>>(db)
                        .is_some()
                    {
                        "Parameter"
                    } else {
                        "Variable"
                    }
                }
                _ => "Binding",
            };
            found_conflicts.push(format!(
                "{type_} `{new_name}` is already declared in function `{function_name}`"
            ));
        });

        let location = binding.psi().file_id().map(|file_id| FileRange {
            file_id,
            range: binding.text_range(),
        });
        conflicts.extend(found_conflicts.into_iter().map(|message| match location {
            Some(location) => RefactoringConflict::at(message, location),
            None => RefactoringConflict::new(message),
        }));
    }

    /// Renames `element` and its `usages` to `new_name`, expanding struct literal field
    /// shorthands and binding field patterns that would otherwise change their meaning.
    pub fn rename_element(
        &self,
        db: &RoverDb,
        transaction: &mut PsiTransaction,
        element: &RenameTarget,
        new_name: &str,
        usages: &[UsageInfo],
    ) -> Result<(), PsiTransactionError> {
        let factory = RsPsiFactory::new();
        let mut editors = FileEditors::default();
        let mut expanded_usages = vec![false; usages.len()];

        let is_field_decl = matches!(
            element,
            RenameTarget::Element(AnyRsElement::NamedFieldDecl(_))
        );
        if !is_field_decl {
            for (index, usage) in usages.iter().enumerate() {
                let Some(usage_element) = &usage.element else {
                    continue;
                };
                let Some(field) = usage_element
                    .ancestor_or_self_with_stop_at::<PsiNode<RsStructLiteralField>>(
                        db,
                        TokenSet::new(&[SyntaxKind::BLOCK.raw()]),
                    )
                else {
                    continue;
                };
                let Some(reference_name) = field.reference_name(db) else {
                    continue;
                };
                let field_syntax = field.syntax_node(db);
                if field.is_shorthand(db) {
                    let new_field = factory.create_struct_literal_field_string(
                        &escape_identifier_if_needed(&reference_name),
                        &escape_identifier_if_needed(new_name),
                    );
                    if let Some(editor) = editors.editor_for(field_syntax.syntax()) {
                        editor.replace(field_syntax.syntax().clone(), new_field.syntax().clone());
                        expanded_usages[index] = true;
                    }
                } else if reference_name == new_name
                    && matches!(
                        field_syntax.expr(),
                        Some(RsExpr::PathExpr(expr))
                            if expr.path().is_some_and(|path| {
                                path.syntax().node_key() == usage_element.node_key()
                            })
                    )
                {
                    if let Some(editor) = editors.editor_for(field_syntax.syntax()) {
                        delete_field_initializer(editor, field_syntax.syntax());
                        expanded_usages[index] = true;
                    }
                }
            }
        }

        let mut renamed_in_new_field = false;
        if let RenameTarget::Element(AnyRsElement::PatBinding(binding)) = element
            && binding
                .parent(db)
                .and_then(|parent| parent.parent(db))
                .is_some_and(|grand_parent| grand_parent.kind() == SyntaxKind::PAT_STRUCT)
        {
            let binding_syntax = binding.syntax_node(db);
            if let Some(identifier) = binding_syntax.identifier() {
                let new_pat_field = factory
                    .create_pat_field_full(identifier.text(), &binding_syntax.syntax().text());
                let new_binding = new_pat_field
                    .syntax()
                    .descendants()
                    .skip(1)
                    .find_map(RsPatBinding::cast);
                if let Some(new_binding) = new_binding
                    && let Some(editor) = editors.editor_for(binding_syntax.syntax())
                {
                    editor.replace(
                        binding_syntax.syntax().clone(),
                        new_pat_field.syntax().clone(),
                    );
                    PsiNode::new(new_binding).set_name(db, editor, new_name);
                    renamed_in_new_field = true;
                }
            }
        }

        for (usage, expanded) in usages.iter().zip(expanded_usages) {
            if expanded || usage.is_non_code_usage {
                continue;
            }
            let Some(reference) = &usage.reference else {
                continue;
            };
            if let Some(capture) = reference.downcast_ref::<RsFormatCaptureReference>() {
                rename_format_capture(transaction, capture, new_name)?;
                continue;
            }
            let Some(syntax) = reference.element().psi().try_syntax(db) else {
                continue;
            };
            if let Some(editor) = editors.editor_for(&syntax) {
                reference.handle_element_rename(db, editor, new_name);
            }
        }

        match element {
            RenameTarget::Element(AnyRsElement::File(file)) => {
                rename_file(db, transaction, file.psi().file_id(), new_name)?;
            }
            RenameTarget::Element(element) => {
                if renamed_in_new_field {
                    // The binding was replaced by a field pattern with the new name.
                } else if let Some(named) = AnyRsNamedElement::from_psi_node(element.psi())
                    && let Some(syntax) = element.psi().try_syntax(db)
                    && let Some(editor) = editors.editor_for(&syntax)
                {
                    named.set_name(db, editor, new_name);
                }
            }
            RenameTarget::FakeMacroExpansion(fake) => {
                if let Some(syntax) = fake.source_syntax(db)
                    && let Some(editor) = editors.editor_for(&syntax)
                {
                    fake.set_name(db, editor, new_name);
                }
            }
            RenameTarget::Directory(path) => rename_directory(db, transaction, path, new_name)?,
        }

        for (_, editor) in editors.editors {
            transaction.add_syntax_edit(editor)?;
        }
        Ok(())
    }

    /// Records the new name of `element`: quoted for lifetimes and labels, unquoted otherwise.
    pub fn prepare_renaming_with_scope(
        &self,
        _db: &RoverDb,
        element: &RenameTarget,
        new_name: &str,
        all_renames: &mut AllRenames,
        _scope: &SearchScope,
    ) {
        let semantic_element = match element {
            RenameTarget::FakeMacroExpansion(fake) => {
                Some(AnyRsElement::from(fake.expanded_element.clone()))
            }
            RenameTarget::Element(element) => Some(element.clone()),
            RenameTarget::Directory(_) => None,
        };
        let is_quoted = matches!(
            semantic_element,
            Some(
                AnyRsElement::Lifetime(_)
                    | AnyRsElement::LifetimeParameter(_)
                    | AnyRsElement::Label(_)
                    | AnyRsElement::LabelDecl(_)
            )
        );
        let rename = if is_quoted {
            ensure_quote(new_name)
        } else {
            new_name.trim_start_matches('\'').to_owned()
        };
        all_renames.insert(element.clone(), rename);
    }

    /// The element to rename when the user renames `element`: the trait item an impl member
    /// implements, or the name in a macro call the element was expanded from.
    pub fn substitute_element_to_rename(
        &self,
        db: &RoverDb,
        element: &RenameTarget,
        _editor: Option<&Editor>,
    ) -> RenameTarget {
        let RenameTarget::Element(element) = element else {
            return element.clone();
        };
        let super_element = element
            .cast::<AnyRsAbstractable>()
            .and_then(|abstractable| abstractable.super_item(db))
            .and_then(|super_item| AnyRsElement::from_psi_node(super_item.psi()))
            .unwrap_or_else(|| element.clone());
        match self.find_fake_element_for_rename_in_macro_body(db, &super_element) {
            Some(fake) => RenameTarget::FakeMacroExpansion(fake),
            None => RenameTarget::Element(super_element),
        }
    }

    /// The references to `element` (to the expanded element for names in macro calls) in
    /// `search_scope`.
    pub fn find_references(
        &self,
        db: &RoverDb,
        element: &RenameTarget,
        search_scope: &SearchScope,
        _search_in_comments_and_strings: bool,
    ) -> Vec<Arc<dyn RsReference>> {
        let refined_element = match element {
            RenameTarget::Element(element) => element.clone(),
            RenameTarget::FakeMacroExpansion(fake) => fake.expanded_element.clone().into(),
            RenameTarget::Directory(_) => return Vec::new(),
        };
        match search_scope {
            SearchScope::Global(scope) => refined_element
                .search_references(db, Some(scope.clone()))
                .into_iter()
                .map(Arc::from)
                .collect(),
            scope => refined_element
                .search_references(db, None)
                .into_iter()
                .filter(|reference| scope_contains_reference(db, scope, reference.as_ref()))
                .map(Arc::from)
                .collect(),
        }
    }

    /// Collects in `all_renames` the elements renamed together with `element`: the
    /// implementations of a trait member and the directory owned by a module.
    pub fn prepare_renaming(
        &self,
        db: &RoverDb,
        element: &RenameTarget,
        new_name: &str,
        all_renames: &mut AllRenames,
    ) {
        let semantic_element = match element {
            RenameTarget::FakeMacroExpansion(fake) => {
                AnyRsElement::from(fake.expanded_element.clone())
            }
            RenameTarget::Element(element) => element.clone(),
            RenameTarget::Directory(_) => return,
        };

        if let Some(abstractable) = semantic_element.cast::<AnyRsAbstractable>() {
            if !matches!(
                RsAbstractableExt::owner(&abstractable, db),
                RsAbstractableOwner::Trait(_)
            ) {
                return;
            }
            for implementation in RsAbstractableExt::search_for_implementations(&abstractable, db) {
                let Some(implementation) = AnyRsElement::from_psi_node(implementation.psi()) else {
                    continue;
                };
                let target =
                    match self.find_fake_element_for_rename_in_macro_body(db, &implementation) {
                        Some(fake) => RenameTarget::FakeMacroExpansion(fake),
                        None => RenameTarget::Element(implementation),
                    };
                all_renames.insert(target, new_name.to_owned());
            }
        } else if let Some(module) = semantic_element.cast::<AnyRsMod>() {
            if let AnyRsMod::File(file) = &module
                && file_declaration_missing(db, file)
            {
                return;
            }
            if module.path_attribute(db).is_some() {
                return;
            }
            let Some(owned_dir) = module.get_owned_directory(db, false) else {
                return;
            };
            all_renames.insert(RenameTarget::Directory(owned_dir), new_name.to_owned());
        }
    }

    fn find_fake_element_for_rename_in_macro_body(
        &self,
        db: &RoverDb,
        element: &AnyRsElement,
    ) -> Option<RsFakeMacroExpansionRenameablePsiElement> {
        let named = AnyRsNamedElement::from_psi_node(element.psi())?;
        let identifier = name_identifier_of(db, &named)?;
        let source_identifier = identifier.find_element_expanded_from(db, true)?;
        let source_parent = PsiNode::new(RsNode::from(source_identifier.parent()?));
        let name = named.name(db)?;
        let kind = match source_parent.kind() {
            SyntaxKind::MACRO_BODY_IDENT => {
                let ident = source_parent.cast::<RsMacroBodyIdent>()?;
                (ident.reference_name(db).as_ref() == Some(&name)).then(|| {
                    RsFakeMacroExpansionRenameablePsiElementKind::BangMacro {
                        source_element: AnyRsElement::MacroBodyIdent(ident),
                    }
                })?
            }
            SyntaxKind::MACRO_BODY_QUOTE_IDENT => {
                let ident = source_parent.cast::<RsMacroBodyQuoteIdent>()?;
                (ident.reference_name(db).as_ref() == Some(&name)).then(|| {
                    RsFakeMacroExpansionRenameablePsiElementKind::BangMacro {
                        source_element: AnyRsElement::MacroBodyQuoteIdent(ident),
                    }
                })?
            }
            SyntaxKind::PATH => {
                let path = source_parent.cast::<RsPath>()?;
                (path.reference_name(db).as_ref() == Some(&name)).then(|| {
                    RsFakeMacroExpansionRenameablePsiElementKind::AttrPath {
                        source_element: source_identifier.clone(),
                    }
                })?
            }
            _ => {
                let source = AnyRsNamedElement::from_psi_node(source_parent)?;
                name_identifier_of(db, &source)?;
                (source.name(db).as_ref() == Some(&name)).then(|| {
                    RsFakeMacroExpansionRenameablePsiElementKind::AttrMacro {
                        source_element: source,
                    }
                })?
            }
        };
        Some(RsFakeMacroExpansionRenameablePsiElement::new(named, kind))
    }
}

fn ensure_quote(name: &str) -> String {
    if name.starts_with('\'') {
        name.to_owned()
    } else {
        format!("'{name}")
    }
}

macro_rules! dispatch_name_identifier {
    ($element:expr, $db:expr; $($variant:ident),+ $(,)?) => {
        match $element {
            $(AnyRsNamedElement::$variant(it) => it.name_identifier($db),)+
            AnyRsNamedElement::File(_)
            | AnyRsNamedElement::TypeReferenceCodeFragmentElement(_) => None,
        }
    };
}

/// The name identifier of `element`, `None` if it is not an `RsNameIdentifierOwner`.
fn name_identifier_of(db: &RoverDb, element: &AnyRsNamedElement) -> Option<SyntaxToken> {
    dispatch_name_identifier!(
        element, db;
        Lifetime, SelfParameter, LifetimeParameter, TypeParameter, ConstParameter, Function,
        PatBinding, Constant, Alias, ExternCrateItem, ModItem, ModDeclItem, StructItem,
        EnumItem, EnumVariant, NamedFieldDecl, TraitItem, TraitAlias, TypeAlias, LabelDecl,
        Macro, MacroBinding, Macro2,
    )
}

/// Whether the module file is not declared by a `mod` item, so it is a crate root, a doctest
/// or an orphan whose directory is not renamed along with it.
fn file_declaration_missing(db: &RoverDb, file: &PsiNode<RsFileNode>) -> bool {
    let RsFileBase::File(original) = RsFile::new(file.clone()).original_file(db) else {
        return true;
    };
    original.psi_node().is_crate_root(db)
        || RsModulesIndex::get_declarations_for(db, &original).is_empty()
}

/// The syntax editors of the files being renamed in, created on demand. Trees that are not
/// files, like macro expansions, can't be edited.
#[derive(Default)]
struct FileEditors {
    editors: IndexMap<FileId, SyntaxEditor>,
}

impl FileEditors {
    fn editor_for(&mut self, node: &SyntaxNode) -> Option<&mut SyntaxEditor> {
        let root = node.root();
        let TreeOrigin::Physical(file_id) = *root.origin() else {
            return None;
        };
        Some(
            self.editors
                .entry(file_id)
                .or_insert_with(|| SyntaxEditor::new(root)),
        )
    }
}

/// Turns `S { foo: foo }` into `S { foo }`.
fn delete_field_initializer(editor: &mut SyntaxEditor, field: &SyntaxNode) {
    let mut previous: Option<SyntaxElement> = None;
    for child in field.children_with_tokens() {
        let kind = child.kind();
        if child
            .as_node()
            .is_some_and(|node| RsExpr::can_cast(node.kind()))
        {
            if let Some(whitespace) = previous
                .take()
                .filter(|it| it.kind() == SyntaxKind::WHITE_SPACE.raw())
            {
                editor.delete(whitespace);
            }
            editor.delete(child.clone());
        } else if kind == SyntaxKind::COLON.raw() {
            editor.delete(child.clone());
        }
        previous = Some(child);
    }
}

/// Moves the file `file_id` so that its module is named `new_name`; `mod.rs` files keep their
/// name.
fn rename_file(
    db: &RoverDb,
    transaction: &mut PsiTransaction,
    file_id: Option<FileId>,
    new_name: &str,
) -> Result<(), PsiTransactionError> {
    let Some(from) = file_id.and_then(|file_id| db.file_path(file_id)) else {
        return Ok(());
    };
    if from.name() == MOD_RS_FILE {
        return Ok(());
    }
    let new_name = if new_name.contains('.') {
        new_name.to_owned()
    } else {
        format!("{new_name}.rs")
    };
    let Some(parent) = from.parent() else {
        return Ok(());
    };
    let to = parent.join(&new_name);
    if to != from {
        add_reference_edits(db, transaction, &from, &to)?;
        transaction.add_file_system_edit(FileSystemEdit::Move { from, to });
    }
    Ok(())
}

/// Adds the edits updating the references to `from` outside of Rust code once it is renamed to
/// `to`.
fn add_reference_edits(
    db: &RoverDb,
    transaction: &mut PsiTransaction,
    from: &VfsPath,
    to: &VfsPath,
) -> Result<(), PsiTransactionError> {
    for (file_id, edit) in file_rename_reference_edits(db, from, to) {
        transaction.add_file_edit(file_id, edit)?;
    }
    Ok(())
}

/// Moves the directory `path` to the directory named `new_name` next to it.
fn rename_directory(
    db: &RoverDb,
    transaction: &mut PsiTransaction,
    path: &VfsPath,
    new_name: &str,
) -> Result<(), PsiTransactionError> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    let new_path = parent.join(new_name);
    if new_path == *path {
        return Ok(());
    }
    add_reference_edits(db, transaction, path, &new_path)?;
    transaction.add_file_system_edit(FileSystemEdit::Move {
        from: path.clone(),
        to: new_path,
    });
    Ok(())
}

/// Whether the part of the reference in its element lies in `scope`.
fn scope_contains_reference(
    db: &RoverDb,
    scope: &SearchScope,
    reference: &dyn RsReference,
) -> bool {
    let element = reference.element().psi();
    let start = element.text_range().start() + reference.range_in_element(db).start();
    let len = reference.range_in_element(db).len();
    contains_range(db, scope, &element, TextRange::at(start, len))
}

fn contains_range(
    db: &RoverDb,
    scope: &SearchScope,
    element: &PsiNode<RsNode>,
    range: TextRange,
) -> bool {
    match scope {
        SearchScope::Local(local) => local
            .scope
            .iter()
            .any(|it| it.tree_id() == element.tree_id() && it.text_range().contains_range(range)),
        SearchScope::Union(scopes) => scopes
            .iter()
            .any(|scope| contains_range(db, scope, element, range)),
        SearchScope::Global(global) => element.file_id().is_some_and(|file_id| {
            db.file_data(file_id)
                .is_some_and(|data| global.contains(file_id, data.source_root()))
        }),
        SearchScope::Directory {
            path,
            with_subdirectories,
        } => element
            .file_id()
            .and_then(|file_id| db.file_path(file_id))
            .is_some_and(|file_path| {
                if *with_subdirectories {
                    file_path.starts_with(path)
                } else {
                    file_path.parent().as_ref() == Some(path)
                }
            }),
    }
}

/// A name in the source of a macro call standing for the element `expanded_element` expanded
/// from it, so that renaming the name renames the element.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsFakeMacroExpansionRenameablePsiElement {
    pub expanded_element: AnyRsNamedElement,
    pub kind: RsFakeMacroExpansionRenameablePsiElementKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RsFakeMacroExpansionRenameablePsiElementKind {
    /// The element is the expansion of `source_element`, the input of an attribute macro.
    AttrMacro { source_element: AnyRsNamedElement },
    /// The name comes from `source_element`, an `RsMacroBodyIdent` or `RsMacroBodyQuoteIdent`
    /// of a `macro_rules!` body.
    BangMacro { source_element: AnyRsElement },
    /// The name comes from the identifier `source_element` of a path in an attribute macro
    /// input.
    AttrPath { source_element: SyntaxToken },
}

impl RsFakeMacroExpansionRenameablePsiElement {
    pub fn new(
        expanded_element: AnyRsNamedElement,
        kind: RsFakeMacroExpansionRenameablePsiElementKind,
    ) -> RsFakeMacroExpansionRenameablePsiElement {
        RsFakeMacroExpansionRenameablePsiElement {
            expanded_element,
            kind,
        }
    }

    pub fn expanded_element(&self) -> &AnyRsNamedElement {
        &self.expanded_element
    }

    /// The parent of the source element.
    pub fn parent(&self, db: &RoverDb) -> Option<PsiNode<RsNode>> {
        match &self.kind {
            RsFakeMacroExpansionRenameablePsiElementKind::AttrMacro { source_element } => {
                source_element.parent(db)
            }
            RsFakeMacroExpansionRenameablePsiElementKind::BangMacro { source_element } => {
                source_element.parent(db)
            }
            RsFakeMacroExpansionRenameablePsiElementKind::AttrPath { source_element } => {
                source_element
                    .parent()
                    .map(|parent| PsiNode::new(RsNode::from(parent)))
            }
        }
    }

    pub fn icon(&self, db: &RoverDb) -> Option<RsIcon> {
        get_presentation(db, &self.expanded_element).icon
    }

    pub fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        self.expanded_element.name(db)
    }

    /// The kind of the expanded element as shown in usage views, e.g. `function`.
    pub fn type_name(&self, db: &RoverDb) -> String {
        RsDescriptionProvider
            .get_element_description(
                db,
                &AnyRsElement::from(self.expanded_element.clone()),
                ElementDescriptionLocation::UsageViewType,
            )
            .unwrap_or_default()
    }

    pub fn name_identifier(&self, db: &RoverDb) -> Option<SyntaxToken> {
        match &self.kind {
            RsFakeMacroExpansionRenameablePsiElementKind::AttrMacro { source_element } => {
                name_identifier_of(db, source_element)
            }
            RsFakeMacroExpansionRenameablePsiElementKind::BangMacro { source_element } => {
                match source_element {
                    AnyRsElement::MacroBodyIdent(ident) => ident.reference_name_element(db),
                    AnyRsElement::MacroBodyQuoteIdent(ident) => ident.reference_name_element(db),
                    _ => None,
                }
            }
            RsFakeMacroExpansionRenameablePsiElementKind::AttrPath { source_element } => {
                Some(source_element.clone())
            }
        }
    }

    /// Renames the source element.
    pub fn set_name(&self, db: &RoverDb, editor: &mut SyntaxEditor, name: &str) {
        match &self.kind {
            RsFakeMacroExpansionRenameablePsiElementKind::AttrMacro { source_element } => {
                source_element.set_name(db, editor, name);
            }
            RsFakeMacroExpansionRenameablePsiElementKind::BangMacro { source_element } => {
                let reference = match source_element {
                    AnyRsElement::MacroBodyIdent(ident) => ident.reference(db),
                    AnyRsElement::MacroBodyQuoteIdent(ident) => ident.reference(db),
                    _ => None,
                };
                match reference {
                    Some(reference) => reference.handle_element_rename(db, editor, name),
                    None => tracing::error!("macro body element without a reference"),
                }
            }
            RsFakeMacroExpansionRenameablePsiElementKind::AttrPath { source_element } => {
                RsReferenceBase::do_rename(db, editor, &source_element.clone().into(), name);
            }
        }
    }

    /// The syntax tree of the source element.
    fn source_syntax(&self, db: &RoverDb) -> Option<SyntaxNode> {
        match &self.kind {
            RsFakeMacroExpansionRenameablePsiElementKind::AttrMacro { source_element } => {
                source_element.psi().try_syntax(db)
            }
            RsFakeMacroExpansionRenameablePsiElementKind::BangMacro { source_element } => {
                source_element.psi().try_syntax(db)
            }
            RsFakeMacroExpansionRenameablePsiElementKind::AttrPath { source_element } => {
                source_element.parent()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rover_db::Change;
    use rover_syntax::text_edit::TextEdit;

    use super::*;

    fn rename(
        text: &str,
        find: impl Fn(&RoverDb, &SyntaxNode) -> RenameTarget,
        usages: impl Fn(&RoverDb, &SyntaxNode) -> Vec<UsageInfo>,
        new_name: &str,
    ) -> String {
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let root = db.rust_syntax(file_id).unwrap();
        let mut transaction = PsiTransaction::new();
        RsRenameProcessor
            .rename_element(
                &db,
                &mut transaction,
                &find(&db, &root),
                new_name,
                &usages(&db, &root),
            )
            .unwrap();
        let edit: TextEdit = transaction
            .into_workspace_edit()
            .text_edits
            .swap_remove(&file_id)
            .unwrap_or_default();
        edit.try_apply(text).unwrap()
    }

    fn node<T: AstNode>(root: &SyntaxNode) -> PsiNode<T> {
        PsiNode::new(root.descendants().find_map(T::cast).unwrap())
    }

    #[test]
    fn ensure_quote_adds_missing_quote() {
        assert_eq!(ensure_quote("a"), "'a");
        assert_eq!(ensure_quote("'a"), "'a");
    }

    #[test]
    fn renaming_shorthand_binding_in_struct_pattern_expands_it() {
        let result = rename(
            "fn f(s: S) { let S { foo } = s; }",
            |_, root| {
                let binding = root
                    .descendants()
                    .filter_map(RsPatBinding::cast)
                    .find(|binding| binding.syntax().text() == "foo")
                    .unwrap();
                RenameTarget::Element(PsiNode::new(binding).into())
            },
            |_, _| Vec::new(),
            "bar",
        );
        assert_eq!(result, "fn f(s: S) { let S { foo: bar } = s; }");
    }

    #[test]
    fn renaming_to_the_field_name_shortens_initializer() {
        let result = rename(
            "fn f() { let x = 1; S { foo: x }; }",
            |_, root| RenameTarget::Element(node::<RsPatBinding>(root).into()),
            |db, root| {
                let path = PsiNode::new(
                    root.descendants()
                        .filter_map(RsPath::cast)
                        .find(|path| path.syntax().text() == "x")
                        .unwrap(),
                );
                vec![UsageInfo {
                    element: Some(path.into()),
                    range_in_element: None,
                    reference: None,
                    is_non_code_usage: false,
                }]
            },
            "foo",
        );
        assert_eq!(result, "fn f() { let foo = 1; S { foo }; }");
    }

    #[test]
    fn renaming_shorthand_usage_keeps_field_name() {
        let result = rename(
            "fn f() { let foo = 1; S { foo }; }",
            |_, root| RenameTarget::Element(node::<RsPatBinding>(root).into()),
            |_, root| {
                vec![UsageInfo {
                    element: Some(node::<RsStructLiteralField>(root).into()),
                    range_in_element: None,
                    reference: None,
                    is_non_code_usage: false,
                }]
            },
            "bar",
        );
        assert_eq!(result, "fn f() { let bar = 1; S { foo: bar }; }");
    }
}
