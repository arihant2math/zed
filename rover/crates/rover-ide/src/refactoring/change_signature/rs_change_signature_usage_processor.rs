//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/changeSignature/RsChangeSignatureUsageProcessor.kt

use rover_base::bundle::RsBundle;
use rover_core::macros::rs_expanded_element::RsExpandedElement;
use rover_core::presentation::{PresentationData, get_presentation};
use rover_core::psi::element::{
    AnyRsElement, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode, RsElement,
};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsItemsOwner, RsAbstractableExt, RsAbstractableOwner,
    RsDocAndAttributeOwnerExt, RsItemsOwnerExt, RsNamedElement, RsQualifiedNamedElementExt,
    RsTraitOrImplExt, RsVisibilityRsVisibleExt,
};
use rover_core::resolve::NamespaceRsNamedElementExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::hints::FileRange;
use crate::framework::refactoring::RefactoringConflict;
use crate::refactoring::change_signature::{
    RsChangeFunctionSignatureConfig, RsFunctionUsage, RsFunctionUsageKind, RsSignatureChangeInfo,
    change_visibility, find_function_usages, process_function, process_function_usage,
};

/// Finds and updates the usages of a function whose signature is changed, and the function
/// itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsChangeSignatureUsageProcessor;

impl RsChangeSignatureUsageProcessor {
    /// The usages of the function and, for a trait method, its implementations and their
    /// usages.
    pub fn find_usages(
        &self,
        db: &RoverDb,
        change_info: &RsSignatureChangeInfo,
    ) -> Vec<RsFunctionUsage> {
        let function = &change_info.config.function;
        let mut usages = find_function_usages(db, function);
        if matches!(function.owner(db), RsAbstractableOwner::Trait(_)) {
            for implementation in function.search_for_implementations(db) {
                let AnyRsAbstractable::Function(method) = implementation else {
                    continue;
                };
                usages.push(RsFunctionUsage::method_implementation(method.clone()));
                usages.extend(find_function_usages(db, &method));
            }
        }
        usages
    }

    /// The name conflicts of the new signature and the usages that will not see the function
    /// with its new visibility.
    pub fn find_conflicts(
        &self,
        db: &RoverDb,
        change_info: &RsSignatureChangeInfo,
        usages: &[RsFunctionUsage],
    ) -> Vec<RefactoringConflict> {
        let mut conflicts = Vec::new();
        let config = &change_info.config;
        let function = &config.function;
        find_name_conflicts(db, function, config, &mut conflicts);
        find_visibility_conflicts(db, function, config, usages, &mut conflicts);
        conflicts
    }

    /// Updates `usage_info`, recording the edits in `editor`, the editor of the file of the
    /// usage. Returns whether the usage was processed; usages are processed only after the
    /// change of the function itself.
    pub fn process_usage(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        change_info: &RsSignatureChangeInfo,
        usage_info: &RsFunctionUsage,
        before_method_change: bool,
        _usages: &[RsFunctionUsage],
    ) -> bool {
        if before_method_change {
            return false;
        }
        let config = &change_info.config;
        match &usage_info.kind {
            RsFunctionUsageKind::MethodImplementation { overridden_method } => {
                process_function(db, editor, config, overridden_method, true);
            }
            _ => process_function_usage(db, editor, config, usage_info),
        }
        true
    }

    /// Changes the function itself, recording the edits in `editor`, the editor of its file.
    pub fn process_primary_method(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        change_info: &RsSignatureChangeInfo,
    ) -> bool {
        let config = &change_info.config;
        process_function(
            db,
            editor,
            config,
            &config.function,
            change_info.change_signature,
        );
        true
    }

    pub fn should_preview_usages(
        &self,
        _change_info: &RsSignatureChangeInfo,
        _usages: &[RsFunctionUsage],
    ) -> bool {
        false
    }

    pub fn setup_default_values(
        &self,
        _change_info: &RsSignatureChangeInfo,
        _usages: &[RsFunctionUsage],
    ) -> bool {
        true
    }
}

fn find_visibility_conflicts(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
    usages: &[RsFunctionUsage],
    conflicts: &mut Vec<RefactoringConflict>,
) {
    let Some(clone) = copy_with_changed_visibility(db, function, config) else {
        return;
    };
    for usage in usages {
        let Some(source_module) = usage.element.containing_mod(db) else {
            continue;
        };
        if clone.is_visible_from(db, &source_module) {
            continue;
        }
        let module_name = source_module.qualified_name(db).unwrap_or_default();
        let message = RsBundle::message(
            "refactoring.change.signature.visibility.conflict",
            &[&module_name],
        );
        conflicts.push(conflict_at(message, &usage.element));
    }
}

/// A copy of `function` in the context of `function` with the visibility of `config`.
fn copy_with_changed_visibility(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
) -> Option<PsiNode<RsFunction>> {
    let context = function.context(db).and_then(AnyRsElement::from_psi_node);
    let place_in_context = |function: &PsiNode<RsFunction>| {
        if let Some(context) = &context {
            function.set_context(db, context);
        }
    };

    let copy = PsiNode::new(function.syntax_node(db).clone_subtree());
    place_in_context(&copy);
    let mut editor = SyntaxEditor::new(copy.syntax(db));
    change_visibility(db, &mut editor, &copy, config);
    let edit = match editor.finish() {
        Ok(edit) => edit,
        Err(error) => {
            tracing::error!("invalid syntax edit: {error}");
            return None;
        }
    };
    let changed = PsiNode::new(RsFunction::cast(edit.new_root)?);
    place_in_context(&changed);
    Some(changed)
}

fn find_name_conflicts(
    db: &RoverDb,
    function: &PsiNode<RsFunction>,
    config: &RsChangeFunctionSignatureConfig,
    conflicts: &mut Vec<RefactoringConflict>,
) {
    let (owner_name, items) = match function.owner(db) {
        RsAbstractableOwner::Impl { impl_, .. } => {
            let items = existing_named_elements(db, impl_.expanded_members(db));
            (Owner::Impl(get_presentation(db, &impl_)), items)
        }
        RsAbstractableOwner::Trait(trait_) => {
            let items = existing_named_elements(db, trait_.expanded_members(db));
            (Owner::Other(get_presentation(db, &trait_)), items)
        }
        _ => {
            let Some(parent) = function.context_strict::<AnyRsItemsOwner>(db) else {
                return;
            };
            let Some(items) = parent
                .expanded_items_cached(db)
                .get_named_elements_if_cfg_enabled(db, &config.name)
            else {
                return;
            };
            (
                Owner::Other(get_presentation(db, &parent)),
                existing_named_elements(db, items),
            )
        }
    };

    let Some(function_element) = AnyRsNamedElement::from_psi_node(function.psi()) else {
        return;
    };
    let function_namespaces = function_element.namespaces(db);
    for item in items {
        if item == function_element || !function_namespaces.intersects(item.namespaces(db)) {
            continue;
        }
        if item.name(db).as_deref() != Some(config.name.as_str()) {
            continue;
        }
        let message = RsBundle::message(
            "refactoring.change.signature.name.conflict",
            &[&config.name, &owner_name.describe()],
        );
        conflicts.push(conflict_at(message, &AnyRsElement::from(item)));
    }
}

/// The owner of the function the name conflicts are searched in.
enum Owner {
    Impl(PresentationData),
    Other(PresentationData),
}

impl Owner {
    fn describe(&self) -> String {
        let (prefix, presentation) = match self {
            Owner::Impl(presentation) => ("impl ", presentation),
            Owner::Other(presentation) => ("", presentation),
        };
        format!(
            "{prefix}{} {}",
            presentation.presentable_text.as_deref().unwrap_or_default(),
            presentation.location_string.as_deref().unwrap_or_default()
        )
    }
}

/// The named `items` that exist after the expansion of macros and attributes.
fn existing_named_elements<T: RsDocAndAttributeOwnerExt + PsiElement>(
    db: &RoverDb,
    items: Vec<T>,
) -> Vec<AnyRsNamedElement> {
    items
        .into_iter()
        .filter(|item| item.exists_after_expansion_self(db))
        .filter_map(|item| AnyRsNamedElement::from_psi_node(item.psi()))
        .collect()
}

fn conflict_at(message: String, element: &AnyRsElement) -> RefactoringConflict {
    match element.psi().file_id() {
        Some(file_id) => RefactoringConflict::at(
            message,
            FileRange {
                file_id,
                range: element.text_range(),
            },
        ),
        None => RefactoringConflict::new(message),
    }
}
