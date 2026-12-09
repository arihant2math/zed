//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/lineMarkers/RsTraitItemImplLineMarkerProvider.kt

use rover_base::bundle::RsBundle;
use rover_base::icons::{RsIcon, RsIcons};
use rover_core::presentation::get_presentation;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    AnyRsAbstractable, AnyRsNamedElement, RsAbstractable, RsAbstractableExt, RsConstantExt,
    RsNamedElement,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsTraitItem;
use rover_syntax::red::SyntaxElement;

use crate::framework::{GutterIconAlignment, LineMarkerInfo, NavigationTarget};

/// A switchable kind of gutter icon, IntelliJ's `GutterIconDescriptor.Option`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GutterIconOption {
    pub id: &'static str,
    pub name: String,
    pub icon: RsIcon,
    pub is_enabled: bool,
}

impl GutterIconOption {
    pub fn new(id: &'static str, name: String, icon: RsIcon) -> GutterIconOption {
        GutterIconOption {
            id,
            name,
            icon,
            is_enabled: true,
        }
    }
}

/// Annotates the implementation of a trait members (const, fn, type) with an icon on the gutter.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsTraitItemImplLineMarkerProvider {
    pub implementing_option: GutterIconOption,
    pub overriding_option: GutterIconOption,
}

impl Default for RsTraitItemImplLineMarkerProvider {
    fn default() -> RsTraitItemImplLineMarkerProvider {
        RsTraitItemImplLineMarkerProvider {
            implementing_option: GutterIconOption::new(
                "rust.implementing.item",
                RsBundle::message("gutter.rust.implementing.item", &[]),
                RsIcons::IMPLEMENTING_METHOD,
            ),
            overriding_option: GutterIconOption::new(
                "rust.overriding.item",
                RsBundle::message("gutter.rust.overriding.item", &[]),
                RsIcons::OVERRIDING_METHOD,
            ),
        }
    }
}

impl RsTraitItemImplLineMarkerProvider {
    /// Not empty, since `get_options` returns not empty array: it means the provider is
    /// configurable.
    pub fn name(&self) -> String {
        String::new()
    }

    pub fn get_options(&self) -> [&GutterIconOption; 2] {
        [&self.implementing_option, &self.overriding_option]
    }

    /// The marker of `el` if it implements or overrides an item of a trait, pointing to that
    /// item.
    pub fn collect_navigation_markers(
        &self,
        db: &RoverDb,
        el: &SyntaxElement,
    ) -> Option<LineMarkerInfo> {
        let SyntaxElement::Node(node) = el else {
            return None;
        };
        let el = AnyRsAbstractable::from_psi_node(PsiNode::new(RsNode::from(node.clone())))?;

        let super_item = el.super_item(db)?;
        let trait_ = super_item.ancestor_strict::<PsiNode<RsTraitItem>>(db)?;

        let (action, icon) = if super_item.is_abstract(db) {
            if !self.implementing_option.is_enabled {
                return None;
            }
            (
                RsBundle::message("tooltip.implements", &[]),
                RsIcons::IMPLEMENTING_METHOD,
            )
        } else {
            if !self.overriding_option.is_enabled {
                return None;
            }
            (
                RsBundle::message("tooltip.overrides", &[]),
                RsIcons::OVERRIDING_METHOD,
            )
        };

        let (type_, element) = match &el {
            AnyRsAbstractable::Constant(constant) => ("constant", constant.name_like_element(db)),
            AnyRsAbstractable::Function(function) => {
                ("method", function.syntax_node(db).identifier()?)
            }
            AnyRsAbstractable::TypeAlias(type_alias) => {
                ("type", type_alias.syntax_node(db).identifier()?)
            }
        };

        let trait_name = trait_.name(db).unwrap_or_default();
        Some(LineMarkerInfo {
            range: element.text_range(),
            icon,
            tooltip: Some(RsBundle::message(
                "tooltip.in",
                &[&action, &type_, &trait_name],
            )),
            alignment: GutterIconAlignment::Left,
            targets: navigation_target(db, &super_item).into_iter().collect(),
        })
    }
}

fn navigation_target(db: &RoverDb, item: &AnyRsAbstractable) -> Option<NavigationTarget> {
    let psi = item.psi();
    let presentation = get_presentation(db, &AnyRsElement::from_psi_node(psi.clone())?);
    let name = presentation.presentable_text.or_else(|| {
        AnyRsNamedElement::from_psi_node(psi.clone())
            .and_then(|named| named.name(db))
            .map(|name| name.to_string())
    });
    let mut target =
        NavigationTarget::new(psi.file_id()?, psi.text_range(), name.unwrap_or_default());
    target.focus_range = support::token(&psi.syntax(db), SyntaxKind::IDENTIFIER.raw())
        .map(|identifier| identifier.text_range());
    target.kind = presentation.icon.map(|icon| icon.kind);
    target.container_name = presentation.location_string.map(Into::into);
    target.element = Some(psi.node_key());
    Some(target)
}
