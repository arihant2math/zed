//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsDeprecationInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{AnyRsElement, FromPsiNode as _, PsiElement as _, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsOuterAttributeOwner, RsAbstractableExt as _,
    RsDocAndAttributeOwnerExt as _, RsElementExt as _, RsMetaItemRsMetaItemPsiOrStubExt as _,
    RsMod as _, RsReferenceElement as _, RsReferenceElementBase as _,
};
use rover_core::psi::rs_file::{RsFile, RsFileBase};
use rover_core::stubs::common::RsMetaItemPsiOrStub as _;
use rover_core::stubs::index::RsModulesIndex;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBinaryOp, RsExternCrateItem, RsFieldLookup, RsIndexExpr, RsLabel, RsLifetime,
    RsMacroBodyIdent, RsMacroBodyQuoteIdent, RsMacroReference, RsMetaItem, RsMethodCall,
    RsModDeclItem, RsPatBinding, RsPatFieldFull, RsPath, RsStructLiteralField,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use semver::{BuildMetadata, Version};

use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

const DEPRECATED_ATTR_NAME: &str = "deprecated";

const SINCE_PARAM_NAME: &str = "since";
const NOTE_PARAM_NAME: &str = "note";
const REASON_PARAM_NAME: &str = "reason";

/// Reports references to items marked with `#[deprecated]` (or `#[rustc_deprecated]`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RsDeprecationInspection;

impl RsDeprecationInspection {
    fn visit_element(
        &self,
        db: &RoverDb,
        ref_: &PsiNode<RsNode>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        // item is non-inline module declaration or not reference element
        if ref_.kind() == SyntaxKind::MOD_DECL_ITEM {
            return;
        }
        let Some(original) = resolve_reference(db, ref_) else {
            return;
        };
        let Some(identifier) = ref_.reference_name_element(db) else {
            return;
        };

        // ignore `Self` identifier
        if identifier.kind() == SyntaxKind::CSELF.raw() {
            return;
        }

        let target_element = match &original {
            AnyRsElement::File(file) => file_declaration(db, file)
                .and_then(|declaration| AnyRsElement::from_psi_node(declaration.psi())),
            _ => match original.cast::<AnyRsAbstractable>() {
                Some(abstractable) if abstractable.owner(db).is_trait_impl() => abstractable
                    .super_item(db)
                    .and_then(|super_item| AnyRsElement::from_psi_node(super_item.psi())),
                _ => Some(original),
            },
        };
        let Some(target_element) = target_element else {
            return;
        };

        self.check_and_register_as_deprecated(db, &identifier, &target_element, holder);
    }

    fn check_and_register_as_deprecated(
        &self,
        db: &RoverDb,
        identifier: &SyntaxToken,
        original: &AnyRsElement,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let Some(owner) = AnyRsOuterAttributeOwner::from_psi_node(original.psi()) else {
            return;
        };
        let Some(attr) = owner.query_attributes(db).deprecated_attribute(db) else {
            return;
        };
        let (message, highlight_type) = extract_deprecated_message(db, &attr, identifier.text());
        let Some(element) = identifier
            .parent()
            .map(|parent| PsiNode::new(RsNode::from(parent)))
        else {
            return;
        };
        let range_in_element = identifier
            .text_range()
            .relative_to(element.text_range())
            .unwrap_or_else(|| TextRange::up_to(element.text_range().len()));
        self.register_lint_problem_with_range_in_element(
            db,
            holder,
            &element,
            message,
            range_in_element,
            highlight_type,
            Vec::new(),
        );
    }
}

/// The element `ref_` refers to, if it is a reference element other than a module declaration.
fn resolve_reference(db: &RoverDb, ref_: &PsiNode<RsNode>) -> Option<AnyRsElement> {
    macro_rules! resolve {
        ($($ty:ty),+) => {
            $(
                if let Some(it) = ref_.cast::<$ty>() {
                    return it.reference(db)?.resolve(db);
                }
            )+
        };
    }
    resolve!(
        RsBinaryOp,
        RsExternCrateItem,
        RsFieldLookup,
        RsIndexExpr,
        RsLabel,
        RsLifetime,
        RsMacroBodyIdent,
        RsMacroBodyQuoteIdent,
        RsMacroReference,
        RsMethodCall,
        RsPatBinding,
        RsPatFieldFull,
        RsPath,
        RsStructLiteralField
    );
    None
}

/// The first `mod` declaration of the file module.
fn file_declaration(
    db: &RoverDb,
    file: &PsiNode<rover_core::psi::element::RsFileNode>,
) -> Option<PsiNode<RsModDeclItem>> {
    let RsFileBase::File(original) = RsFile::new(file.clone()).original_file(db) else {
        return None;
    };
    if original.psi_node().is_crate_root(db) {
        return None;
    }
    RsModulesIndex::get_declarations_for(db, &original)
        .into_iter()
        .next()
}

impl RsLocalInspectionTool for RsDeprecationInspection {
    fn short_name(&self) -> &'static str {
        "RsDeprecation"
    }

    fn display_name(&self) -> String {
        RsBundle::message("deprecated.item", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(ref_) = node_of::<RsNode>(element) {
            self.visit_element(db, &ref_, holder);
        }
    }
}

impl RsLintInspection for RsDeprecationInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::Deprecated)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DeprecatedAttribute {
    note: Option<String>,
    since: Option<String>,
}

/// The message of the deprecation `attr` of the item referenced as `item`, highlighted as
/// deprecated unless the deprecation only takes effect in a future version.
fn extract_deprecated_message(
    db: &RoverDb,
    attr: &PsiNode<RsMetaItem>,
    item: &str,
) -> (String, RsLintHighlightingType) {
    let DeprecatedAttribute { note, since } =
        if attr.name(db).as_deref() == Some(DEPRECATED_ATTR_NAME) {
            extract(db, attr, NOTE_PARAM_NAME, SINCE_PARAM_NAME)
        } else {
            extract(db, attr, REASON_PARAM_NAME, SINCE_PARAM_NAME)
        };

    if is_presently_deprecated(db, attr, since.as_deref()) {
        let mut message = format!("`{item}` is deprecated");
        if let Some(since) = &since {
            message.push_str(" since ");
            message.push_str(since);
        }
        if let Some(note) = &note {
            message.push_str(": ");
            message.push_str(note);
        }
        (message, RsLintHighlightingType::DEPRECATED)
    } else {
        let mut message = format!(
            "`{item}` will be deprecated from {}",
            since.as_deref().unwrap_or("null")
        );
        if let Some(note) = &note {
            message.push_str(": ");
            message.push_str(note);
        }
        (message, RsLintHighlightingType::WEAK_WARNING)
    }
}

/// Whether the deprecation of `attr` is in effect in the current version of its package, as
/// opposed to the future. Assumed when the versions cannot be compared.
fn is_presently_deprecated(db: &RoverDb, attr: &PsiNode<RsMetaItem>, since: Option<&str>) -> bool {
    // In case we can't check if the `sinceVersion` is at least the `currentVersion` just assume it is
    let Some(since_version) = since.and_then(|since| parse_version(since, false)) else {
        return true;
    };
    let Some(current_version) = attr
        .containing_cargo_package(db)
        .and_then(|package| parse_version(&package.version(), true))
    else {
        return true;
    };

    current_version >= since_version
}

/// Parses a semantic version, ignoring the build metadata. A non-strict version may omit the
/// minor and patch components and have a `v` prefix.
fn parse_version(text: &str, strict: bool) -> Option<Version> {
    let mut version = if strict {
        Version::parse(text).ok()?
    } else {
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let (text, build) = match text.split_once('+') {
            Some((text, build)) => (text, Some(build)),
            None => (text, None),
        };
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let mut components = core.split('.');
        let major = components.next()?;
        let minor = components.next().unwrap_or("0");
        let patch = components.next().unwrap_or("0");
        if components.next().is_some() {
            return None;
        }
        let mut normalized = format!("{major}.{minor}.{patch}");
        if let Some(pre) = pre {
            normalized.push('-');
            normalized.push_str(pre);
        }
        if let Some(build) = build {
            normalized.push('+');
            normalized.push_str(build);
        }
        Version::parse(&normalized).ok()?
    };
    version.build = BuildMetadata::EMPTY;
    Some(version)
}

fn extract(
    db: &RoverDb,
    attr: &PsiNode<RsMetaItem>,
    note_param_name: &str,
    since_param_name: &str,
) -> DeprecatedAttribute {
    let params = attr
        .meta_item_args(db)
        .map(|args| args.meta_item_list(db))
        .unwrap_or_default();
    DeprecatedAttribute {
        note: get_by_name(db, &params, note_param_name),
        since: get_by_name(db, &params, since_param_name),
    }
}

fn get_by_name(db: &RoverDb, params: &[PsiNode<RsMetaItem>], name: &str) -> Option<String> {
    params
        .iter()
        .find(|param| param.name(db).as_deref() == Some(name))?
        .value(db)
}
