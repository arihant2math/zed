//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/RsDeriveCompletionProvider.kt

use rover_base::icons::RsIcons;
use rover_base::stdext::MultiMap;
use rover_core::import::{
    ImportCandidate, ImportCandidatesCollector, ImportContext, Type as ImportContextType,
};
use rover_core::lang_core::{DbPsiPattern, RsPsiPattern};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsStructOrEnumItemElement, RsFunctionExt, RsGenericDeclarationExt, RsTypeDeclarationElement,
};
use rover_core::resolve::{
    ImplLookup, KnownDerivableTrait, KnownItemsRsElementExt, ScopeEntry, create_processor,
    filter_derive_proc_macros, process_proc_macro_resolve_variants,
};
use rover_core::types::TraitRef;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsFunction, RsPath};
use rover_syntax::pattern::{ProcessingContext, psi_element, psi_element_of};
use rover_syntax::red::SyntaxToken;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::completion::lookup_elements::LookupElementsLookupElementExt;
use crate::completion::rs_common_completion_provider::{
    RsCommonCompletionProviderInsertionContextExt, RsCommonCompletionProviderLookupElementExt,
};
use crate::completion::rs_completion_provider::RsCompletionProvider;
use crate::completion::rs_lookup_element::{ElementKind, RsLookupElementProperties};
use crate::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};
use crate::framework::prefix_matcher::CamelHumpMatcher;

/// Completes the derivable traits in `#[derive(...)]`: the standard ones (together with the
/// groups of traits they depend on) and the derive proc macros, in scope or importable.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsDeriveCompletionProvider;

impl CompletionProvider for RsDeriveCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let position = &parameters.position;
        Self::add_completions_for_stdlib_builtin_derives(db, position, result);

        let Some(path) = position.parent().and_then(RsPath::cast).map(PsiNode::new) else {
            return;
        };
        let mut processed_elements = MultiMap::new();
        Self::add_completions_for_in_scope_derives(db, &path, result, &mut processed_elements);
        Self::add_completions_for_out_of_scope_derives(db, &path, result, &processed_elements);
    }
}

impl RsCompletionProvider for RsDeriveCompletionProvider {
    fn element_pattern(&self) -> DbPsiPattern {
        psi_element()
            // avoid completion in non primitive path like `derive[std::/*caret*/]`
            .with_parent(
                psi_element_of::<RsPath>()
                    .with("PrimitivePath", |element| {
                        element
                            .as_node()
                            .and_then(|node| RsPath::cast(node.clone()))
                            .is_some_and(|path| path.path().is_none())
                    })
                    .with_parent(RsPsiPattern::derived_trait_meta_item()),
            )
            .into()
    }
}

impl RsDeriveCompletionProvider {
    /// The derives of the standard library don't have corresponding proc macros, so they are
    /// hardcoded. Unavailable and already derived traits are skipped.
    fn add_completions_for_stdlib_builtin_derives(
        db: &RoverDb,
        position: &SyntaxToken,
        result: &mut CompletionResultSet,
    ) {
        let Some(owner) = position.parent_ancestors().find_map(|node| {
            AnyRsStructOrEnumItemElement::from_psi_node(PsiNode::new(RsNode::from(node)))
        }) else {
            return;
        };
        let owner_type = owner.declared_type(db);
        let lookup = ImplLookup::relative_to(db, &owner);
        let known_items = owner.known_items(db);

        // Filter unavailable and already derived
        let is_derivable = |derivable: &KnownDerivableTrait| {
            let Some(trait_) = derivable.find_trait(db, &known_items) else {
                return false;
            };
            let bound_trait = if matches!(
                derivable,
                KnownDerivableTrait::PartialOrd | KnownDerivableTrait::PartialEq
            ) {
                trait_.with_subst(db, std::slice::from_ref(&owner_type))
            } else {
                trait_.with_default_subst(db)
            };
            !lookup.can_select(&TraitRef::new(owner_type.clone(), bound_trait), 0)
        };

        for derivable in KnownDerivableTrait::VALUES
            .iter()
            .filter(|it| it.is_std())
            .filter(|it| is_derivable(it))
        {
            let trait_with_dependencies: Vec<KnownDerivableTrait> = derivable
                .with_dependencies()
                .into_iter()
                .filter(|it| is_derivable(it))
                .collect();
            // if `trait_with_dependencies` contains only one element
            // then all derivable dependencies are already satisfied
            // and `trait_with_dependencies` contains only `derivable` element
            if trait_with_dependencies.len() > 1 {
                let names: Vec<&str> = trait_with_dependencies.iter().map(|it| it.name()).collect();
                let element =
                    LookupElement::create(names.join(", ")).with_icon(RsIcons::PROC_MACRO);
                result.add_element(element.to_rs_lookup_element(RsLookupElementProperties {
                    element_kind: ElementKind::DeriveGroup,
                    ..RsLookupElementProperties::default()
                }));
            }
            result.add_element(Self::create_lookup_element(derivable.name(), None));
        }
    }

    fn add_completions_for_in_scope_derives(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        result: &mut CompletionResultSet,
        processed_elements: &mut MultiMap<SmolStr, AnyRsElement>,
    ) {
        let mut processor = create_processor(|entry| {
            result.add_element(Self::create_lookup_element(entry.name(), None));
            processed_elements.put_value(SmolStr::new(entry.name()), entry.element());
        });
        let mut filtered = filter_derive_proc_macros(db, &mut processor);
        process_proc_macro_resolve_variants(db, path, &mut filtered, true);
    }

    fn add_completions_for_out_of_scope_derives(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        result: &mut CompletionResultSet,
        processed_elements: &MultiMap<SmolStr, AnyRsElement>,
    ) {
        let Some(import_context) =
            ImportContext::from_rs_path(db, path, ImportContextType::Completion)
        else {
            return;
        };
        let candidates = ImportCandidatesCollector::get_completion_candidates(
            db,
            &import_context,
            |names| sort_matching(result.prefix_matcher(), names),
            processed_elements,
        );
        for candidate in &candidates {
            let Some(function) =
                AnyRsElement::from(candidate.item.clone()).cast::<PsiNode<RsFunction>>()
            else {
                continue;
            };
            if !function.is_custom_derive_proc_macro_def(db) {
                continue;
            }
            let Some(name) = function.proc_macro_name(db) else {
                continue;
            };
            result.add_element(Self::create_lookup_element(&name, Some(candidate)));
        }
    }

    fn create_lookup_element(name: &str, candidate: Option<&ImportCandidate>) -> LookupElement {
        let builder = LookupElement::create(name).with_icon(RsIcons::PROC_MACRO);
        let properties = RsLookupElementProperties {
            element_kind: ElementKind::Derive,
            ..RsLookupElementProperties::default()
        };
        match candidate {
            Some(candidate) => {
                let import_candidate = candidate.clone();
                builder
                    .with_insert_handler(
                        move |context: &mut InsertionContext<'_>, _: &LookupElement| {
                            context.import(&import_candidate)
                        },
                    )
                    .with_tail_text(format!(" ({})", candidate.info.use_path()), true)
                    .to_rs_lookup_element(properties)
                    .with_import_candidate(candidate.clone())
            }
            None => builder.to_rs_lookup_element(properties),
        }
    }
}

/// The names matching the prefix of `matcher`: the start matches first, each group sorted
/// case-insensitively, IntelliJ's `PrefixMatcher.sortMatching`.
fn sort_matching(matcher: &CamelHumpMatcher, names: &FxHashSet<SmolStr>) -> Vec<SmolStr> {
    if matcher.prefix().is_empty() {
        return names.iter().cloned().collect();
    }
    let mut sorted: Vec<SmolStr> = names
        .iter()
        .filter(|name| matcher.prefix_matches(name))
        .cloned()
        .collect();
    sorted.sort_by(|a, b| {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
    });
    let (start_matches, other_matches): (Vec<SmolStr>, Vec<SmolStr>) = sorted
        .into_iter()
        .partition(|name| matcher.is_start_match(name));
    start_matches.into_iter().chain(other_matches).collect()
}
