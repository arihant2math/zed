//! Navigation: definitions, declarations, type definitions, implementations, usages, symbols
//! and parent modules.

use std::cmp::Reverse;

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::{
    AnyRsElement, AnyRsMod, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode,
};
use rover_core::psi::ext::{AnyRsAbstractable, RsAbstractableExt, search_references_to_any};
use rover_core::psi::rs_file::RsFile;
use rover_core::stubs::index::rs_modules_index::RsModulesIndex;
use rover_db::{GlobalSearchScope, RoverDb};
use rover_ide::framework::{
    CamelHumpMatcher, FilePosition, NavigationTarget, ReadWriteAccess, UsageInfo,
};
use rover_ide::navigation::goto::{
    RsClassNavigationContributor, RsImplsSearch, RsNavigationContributorBase,
    RsSymbolNavigationContributor, RsTypeDeclarationProvider, goto_super_targets,
};
use rover_ide::search::{RsReadWriteAccessDetector, RsTestSourcesFilter, RsUsageTypeProvider};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::{SyntaxElement, TokenAtOffset};
use rover_syntax::toml_syntax::{TomlKeySegment, TomlSyntaxKind};
use rover_toml::resolve::{CargoTomlReference, CargoTomlReferenceContributor};
use rover_toml::toml::UtilFileIdExt;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::engine::analysis::{
    navigation_target, reference_range, target_elements, token_at_position,
};

/// The most symbols a workspace symbol search returns.
const WORKSPACE_SYMBOLS_LIMIT: usize = 128;

fn targets(db: &RoverDb, elements: &[AnyRsElement]) -> Vec<NavigationTarget> {
    let mut seen = FxHashSet::default();
    elements
        .iter()
        .filter_map(|element| navigation_target(db, element))
        .filter(|target| seen.insert((target.file_id, target.full_range)))
        .collect()
}

pub fn definition(db: &RoverDb, position: FilePosition) -> Vec<NavigationTarget> {
    if position.file_id.is_cargo_toml(db) {
        return cargo_toml_definition(db, position);
    }
    targets(db, &target_elements(db, position))
}

/// The targets of the references of `Cargo.toml` at `position`: dependencies, paths, features
/// and items inherited from the workspace.
fn cargo_toml_definition(db: &RoverDb, position: FilePosition) -> Vec<NavigationTarget> {
    let Some(file) = db.parse_toml_file(position.file_id) else {
        return Vec::new();
    };
    let token = match file.syntax().token_at_offset(position.offset) {
        TokenAtOffset::None => return Vec::new(),
        TokenAtOffset::Single(token) => token,
        TokenAtOffset::Between(left, right) => {
            let is_trivia = |kind| {
                kind == TomlSyntaxKind::WHITESPACE.raw() || kind == TomlSyntaxKind::NEWLINE.raw()
            };
            if is_trivia(right.kind()) { left } else { right }
        }
    };
    let mut result = Vec::new();
    for node in token.parent_ancestors() {
        let start = node.text_range().start();
        for reference in CargoTomlReferenceContributor::get_references(db, &node) {
            if !(reference.range_in_element() + start).contains_inclusive(position.offset) {
                continue;
            }
            match reference {
                CargoTomlReference::Dependency(reference) => {
                    result.extend(
                        reference
                            .resolve(db)
                            .and_then(|file| file.file_id())
                            .and_then(|file_id| file_target(db, file_id)),
                    );
                }
                CargoTomlReference::File(reference) => {
                    result.extend(
                        reference.multi_resolve(db).iter().filter_map(|path| {
                            file_target(db, db.vfs().find_file(path)?.file_id())
                        }),
                    );
                }
                CargoTomlReference::FeatureDependency(reference) => {
                    result.extend(
                        reference
                            .multi_resolve(db)
                            .iter()
                            .filter_map(segment_target),
                    );
                }
                CargoTomlReference::DependencyFeature(reference) => {
                    result.extend(
                        reference
                            .multi_resolve(db)
                            .iter()
                            .filter_map(segment_target),
                    );
                }
                CargoTomlReference::Workspace(reference) => {
                    result.extend(reference.resolve(db).as_ref().and_then(segment_target));
                }
            }
        }
        if !result.is_empty() {
            break;
        }
    }
    result
}

fn segment_target(segment: &TomlKeySegment) -> Option<NavigationTarget> {
    let range = segment.syntax().text_range();
    let mut target = NavigationTarget::new(
        segment.syntax().file_id()?,
        range,
        segment.name().unwrap_or_default(),
    );
    target.focus_range = Some(range);
    Some(target)
}

fn file_target(db: &RoverDb, file_id: FileId) -> Option<NavigationTarget> {
    let file = db.vfs().file(file_id)?;
    let length = TextSize::from(u32::try_from(file.length()).unwrap_or(u32::MAX));
    Some(NavigationTarget::new(
        file_id,
        TextRange::up_to(length),
        file.name(),
    ))
}

/// Like the definition, except that trait impl members lead to the trait member they
/// implement and module files to their `mod` declarations.
pub fn declaration(db: &RoverDb, position: FilePosition) -> Vec<NavigationTarget> {
    let elements: Vec<AnyRsElement> = target_elements(db, position)
        .into_iter()
        .flat_map(|element| declarations_of(db, element))
        .collect();
    targets(db, &elements)
}

fn declarations_of(db: &RoverDb, element: AnyRsElement) -> Vec<AnyRsElement> {
    if let AnyRsElement::File(file) = &element {
        let declarations: Vec<AnyRsElement> =
            RsModulesIndex::get_declarations_for(db, &RsFile::new(file.clone()))
                .into_iter()
                .filter_map(|declaration| AnyRsElement::from_psi_node(declaration.psi()))
                .collect();
        if !declarations.is_empty() {
            return declarations;
        }
    }
    if let Some(abstractable) = AnyRsAbstractable::from_psi_node(element.psi())
        && abstractable.owner(db).is_trait_impl()
        && let Some(super_item) = abstractable.super_item(db)
        && let Some(super_element) = AnyRsElement::from_psi_node(super_item.psi())
    {
        return vec![super_element];
    }
    vec![element]
}

pub fn type_definition(db: &RoverDb, position: FilePosition) -> Vec<NavigationTarget> {
    let elements: Vec<AnyRsElement> = target_elements(db, position)
        .iter()
        .filter_map(|element| RsTypeDeclarationProvider.get_symbol_type_declarations(db, element))
        .flatten()
        .collect();
    targets(db, &elements)
}

pub fn implementation(db: &RoverDb, position: FilePosition) -> Vec<NavigationTarget> {
    let mut implementations = Vec::new();
    for element in target_elements(db, position) {
        RsImplsSearch.process_query(db, &element, &mut |implementation| {
            implementations.push(implementation);
            true
        });
    }
    targets(db, &implementations)
}

/// The usages of the element at `position`, in all workspace files or only in `file`.
pub fn usages(
    db: &RoverDb,
    position: FilePosition,
    include_declaration: bool,
    file: Option<FileId>,
) -> Vec<UsageInfo> {
    let scope = match file {
        Some(file) => GlobalSearchScope::files([file]),
        None => GlobalSearchScope::All,
    };
    let mut usages = Vec::new();
    let mut seen = FxHashSet::default();
    let elements = target_elements(db, position);
    if include_declaration {
        for element in &elements {
            if let Some(target) = navigation_target(db, element)
                && let Some(range) = target.focus_range
                && file.is_none_or(|file| file == target.file_id)
                && seen.insert((target.file_id, range))
            {
                let mut usage = UsageInfo::new(target.file_id, range);
                usage.access = Some(ReadWriteAccess::Write);
                if file.is_none() {
                    usage.is_test_usage = RsTestSourcesFilter::is_test_code(db, &element.psi());
                }
                usages.push(usage);
            }
        }
    }
    for reference in search_references_to_any(db, &elements, Some(scope)) {
        let referencing = reference.element();
        let Some(file_id) = referencing.psi().file_id() else {
            continue;
        };
        let Some(range) = reference_range(db, reference.as_ref()) else {
            continue;
        };
        if !seen.insert((file_id, range)) {
            continue;
        }
        let mut usage = UsageInfo::new(file_id, range);
        usage.element = Some(referencing.psi().node_key());
        usage.access =
            Some(RsReadWriteAccessDetector.get_expression_access(db, &referencing.psi()));
        if file.is_none() {
            classify_usage(db, &referencing.psi(), &mut usage);
        }
        usages.push(usage);
    }
    usages.sort_by_key(|usage| (usage.file_id, usage.range.start()));
    usages
}

/// Fills in the kind of the usage `element` and whether it is in test code, which Find Usages
/// groups usages by.
fn classify_usage(db: &RoverDb, element: &PsiNode<RsNode>, usage: &mut UsageInfo) {
    usage.is_test_usage = RsTestSourcesFilter::is_test_code(db, element);
    if let Some(syntax) = element.try_syntax(db) {
        usage.usage_type = RsUsageTypeProvider.get_usage_type(db, &SyntaxElement::Node(syntax));
    }
}

/// The occurrences of the element at `position` in its file.
pub fn highlights(db: &RoverDb, position: FilePosition) -> Vec<UsageInfo> {
    if token_at_position(db, position).is_none() {
        return Vec::new();
    }
    usages(db, position, true, Some(position.file_id))
}

/// The named items of the workspace matching `query`.
pub fn workspace_symbols(db: &RoverDb, query: &str) -> Vec<NavigationTarget> {
    let matcher = CamelHumpMatcher::new(query, false);
    let scope = GlobalSearchScope::Project;
    let mut found = Vec::new();
    let contributors: [&dyn RsNavigationContributorBase; 2] = [
        &RsClassNavigationContributor,
        &RsSymbolNavigationContributor,
    ];
    let mut seen = FxHashSet::default();
    for contributor in contributors {
        let mut names = Vec::new();
        contributor.process_names(db, &scope, &mut |name| {
            if query.is_empty() || matcher.prefix_matches(name) {
                names.push((Reverse(matcher.matching_degree(name)), SmolStr::new(name)));
            }
            true
        });
        names.sort_unstable();
        for (_, name) in names {
            contributor.process_elements_with_name(db, &name, &scope, &mut |element| {
                let element = AnyRsElement::from(element);
                if seen.insert(element.node_key())
                    && let Some(target) = navigation_target(db, &element)
                {
                    found.push(target);
                }
                found.len() < WORKSPACE_SYMBOLS_LIMIT
            });
            if found.len() >= WORKSPACE_SYMBOLS_LIMIT {
                return found;
            }
        }
    }
    found
}

/// The `mod` declarations of the module containing `position`, or the manifest of its
/// package for crate roots.
pub fn parent_module(db: &RoverDb, position: FilePosition) -> Vec<NavigationTarget> {
    let Some(token) = token_at_position(db, position) else {
        return Vec::new();
    };
    let Some(parent) = token.parent() else {
        return Vec::new();
    };
    let element = PsiNode::new(RsNode::from(parent));
    let Some(module) = element.containing_mod(db) else {
        return Vec::new();
    };
    match &module {
        AnyRsMod::File(file) => {
            let file = RsFile::new(file.clone());
            let declarations: Vec<AnyRsElement> = RsModulesIndex::get_declarations_for(db, &file)
                .into_iter()
                .filter_map(|declaration| AnyRsElement::from_psi_node(declaration.psi()))
                .collect();
            if declarations.is_empty() {
                return goto_super_targets(db, &module);
            }
            targets(db, &declarations)
        }
        _ => AnyRsElement::from_psi_node(module.psi())
            .and_then(|element| navigation_target(db, &element))
            .into_iter()
            .collect(),
    }
}

/// The super items of the item at `position`.
pub fn goto_super(db: &RoverDb, position: FilePosition) -> Vec<NavigationTarget> {
    let Some(token) = token_at_position(db, position) else {
        return Vec::new();
    };
    let Some(parent) = token.parent() else {
        return Vec::new();
    };
    goto_super_targets(db, &PsiNode::new(RsNode::from(parent)))
}
