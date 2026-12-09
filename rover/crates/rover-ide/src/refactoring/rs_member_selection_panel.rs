//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/RsMemberSelectionPanel.kt

use rover_base::icons::IconKind;
use rover_core::psi::element::AnyRsItemElement;
use rover_db::RoverDb;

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
        todo!()
    }

    /// Checks exactly the members whose rows are `selected`.
    pub fn set_selected(&mut self, selected: &[u32]) {
        todo!()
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
        todo!()
    }
}
