//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/ui.kt

use std::hash::{Hash, Hasher};

use rover_base::icons::IconKind;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsStructItem;

use crate::framework::refactoring::{MemberChooserItem, StructMemberChooserUi};
use crate::refactoring::generate::struct_member::StructMember;

/// Asks `ui` which of `fields` to use, `None` if the user cancelled.
pub fn show_struct_member_chooser_dialog(
    db: &RoverDb,
    ui: &mut dyn StructMemberChooserUi,
    struct_item: &PsiNode<RsStructItem>,
    fields: &[StructMember],
    title: &str,
    allow_empty_selection: bool,
) -> Option<Vec<StructMember>> {
    todo!()
}

/// A field in the member chooser, shown below its struct.
#[derive(Debug, Clone)]
pub struct RsStructMemberChooserObject {
    pub parent_name: Option<String>,
    pub parent_icon_kind: Option<IconKind>,
    pub member: StructMember,
}

impl RsStructMemberChooserObject {
    pub fn new(
        parent_name: Option<String>,
        parent_icon_kind: Option<IconKind>,
        member: StructMember,
    ) -> RsStructMemberChooserObject {
        RsStructMemberChooserObject {
            parent_name,
            parent_icon_kind,
            member,
        }
    }

    pub fn text(&self) -> String {
        self.member.dialog_representation()
    }

    pub fn icon_kind(&self) -> IconKind {
        IconKind::Field
    }

    pub fn to_item(&self, id: u32) -> MemberChooserItem {
        MemberChooserItem {
            id,
            label: self.text(),
            icon_kind: Some(self.icon_kind()),
            selected_by_default: true,
        }
    }
}

impl PartialEq for RsStructMemberChooserObject {
    fn eq(&self, other: &RsStructMemberChooserObject) -> bool {
        self.member == other.member
    }
}

impl Eq for RsStructMemberChooserObject {}

impl Hash for RsStructMemberChooserObject {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.text().hash(state);
    }
}
