//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsMemberSelectionPanel.kt

use rover_base::icons::{IconKind, RsIcons};
use rover_core::psi::element::{AnyRsItemElement, AnyRsMod};
use rover_core::psi::ext::{
    RsAbstractable, RsEnumItemExt, RsImplItemExt, RsMod, RsModItemExt, RsStructItemExt,
    RsTraitAliasExt, RsTraitItemExt,
};
use rover_db::RoverDb;

use crate::docs::rs_documentation_provider::RsDocumentationProviderExt;
use crate::framework::refactoring::{ExtractTraitMember, RsMemberInfo};

/// A titled list of members with check boxes, as shown by "Extract trait".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsMemberSelectionPanel {
    pub title: String,
    pub table: RsMemberSelectionTable,
}

impl RsMemberSelectionPanel {
    pub fn new(title: impl Into<String>, member_info: Vec<RsMemberInfo>) -> RsMemberSelectionPanel {
        RsMemberSelectionPanel {
            title: title.into(),
            table: RsMemberSelectionTable::new(member_info),
        }
    }

    pub fn table(&self) -> &RsMemberSelectionTable {
        &self.table
    }

    pub fn table_mut(&mut self) -> &mut RsMemberSelectionTable {
        &mut self.table
    }
}

/// The rows of a [`RsMemberSelectionPanel`]: a check box, the icon and the display name of
/// each member. There is no abstract column, and no visibility or override icons since the
/// visibility is part of the display name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsMemberSelectionTable {
    member_infos: Vec<RsMemberInfo>,
}

impl RsMemberSelectionTable {
    pub fn new(member_info: Vec<RsMemberInfo>) -> RsMemberSelectionTable {
        RsMemberSelectionTable {
            member_infos: member_info,
        }
    }

    pub fn member_infos(&self) -> &[RsMemberInfo] {
        &self.member_infos
    }

    /// The rows of the table, identified by the index of their member.
    pub fn rows(&self, db: &RoverDb) -> Vec<ExtractTraitMember> {
        self.member_infos
            .iter()
            .enumerate()
            .map(|(id, info)| ExtractTraitMember {
                id: id as u32,
                label: info.display_name.clone(),
                icon_kind: item_icon_kind(db, &info.member),
                selected: info.is_checked,
            })
            .collect()
    }

    /// Checks exactly the members whose rows are `selected`.
    pub fn set_selected(&mut self, selected: &[u32]) {
        for (id, info) in self.member_infos.iter_mut().enumerate() {
            info.is_checked = selected.contains(&(id as u32));
        }
    }

    pub fn selected_member_infos(&self) -> Vec<RsMemberInfo> {
        self.member_infos
            .iter()
            .filter(|it| it.is_checked)
            .cloned()
            .collect()
    }

    pub fn get_abstract_column_value(&self, _member_info: &RsMemberInfo) -> Option<bool> {
        None
    }

    pub fn is_abstract_column_editable(&self, _row_index: usize) -> bool {
        false
    }

    pub fn get_override_icon(&self, _member_info: &RsMemberInfo) -> Option<IconKind> {
        None
    }
}

impl RsMemberInfo {
    /// The info of `member`, displayed as `mod name` for modules and as its plain-text
    /// signature otherwise.
    pub fn from_member(db: &RoverDb, member: AnyRsItemElement, is_checked: bool) -> RsMemberInfo {
        let display_name = if let AnyRsItemElement::ModItem(mod_item) = &member {
            let name = AnyRsMod::ModItem(mod_item.clone()).mod_name(db);
            format!("mod {}", name.as_deref().unwrap_or_default())
        } else {
            let mut signature = String::new();
            member.signature(db, &mut signature);
            unescape_html(&remove_html_tags(&signature))
        };
        RsMemberInfo::new(member, is_checked, display_name)
    }
}

fn item_icon_kind(db: &RoverDb, item: &AnyRsItemElement) -> Option<IconKind> {
    let icon = match item {
        AnyRsItemElement::Constant(it) => RsAbstractable::icon(it, db, 0, true),
        AnyRsItemElement::EnumItem(it) => RsEnumItemExt::icon(it, db, 0),
        AnyRsItemElement::Function(it) => RsAbstractable::icon(it, db, 0, true),
        AnyRsItemElement::ImplItem(it) => RsImplItemExt::icon(it, db, 0),
        AnyRsItemElement::Macro2(_) => RsIcons::MACRO2,
        AnyRsItemElement::ModItem(it) => RsModItemExt::icon(it, db, 0),
        AnyRsItemElement::StructItem(it) => RsStructItemExt::icon(it, db, 0),
        AnyRsItemElement::TraitAlias(it) => RsTraitAliasExt::icon(it, db, 0),
        AnyRsItemElement::TraitItem(it) => RsTraitItemExt::icon(it, db, 0),
        AnyRsItemElement::TypeAlias(it) => RsAbstractable::icon(it, db, 0, true),
        AnyRsItemElement::ExternCrateItem(_)
        | AnyRsItemElement::ForeignModItem(_)
        | AnyRsItemElement::ModDeclItem(_)
        | AnyRsItemElement::UseItem(_) => return None,
    };
    Some(icon.kind)
}

fn remove_html_tags(html: &str) -> String {
    let mut result = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => result.push(c),
            _ => {}
        }
    }
    result
}

fn unescape_html(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        result.push_str(&rest[..start]);
        rest = &rest[start..];
        let entity = rest.find(';').filter(|&end| end <= 8).and_then(|end| {
            let replacement = match &rest[1..end] {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" | "#39" => '\'',
                "nbsp" => '\u{a0}',
                _ => return None,
            };
            Some((replacement, end + 1))
        });
        match entity {
            Some((replacement, len)) => {
                result.push(replacement);
                rest = &rest[len..];
            }
            None => {
                result.push('&');
                rest = &rest[1..];
            }
        }
    }
    result.push_str(rest);
    result
}
