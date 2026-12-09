//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/generate/ui.kt

use std::hash::{Hash, Hasher};

use rover_base::icons::IconKind;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsNamedElement, RsStructItemExt};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsStructItem;

use crate::framework::refactoring::{MemberChooserData, MemberChooserItem, StructMemberChooserUi};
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
    let parent_name = struct_item.name(db).map(|it| it.to_string());
    let parent_icon_kind = Some(struct_item.icon(db, 0).kind);
    let arguments: Vec<RsStructMemberChooserObject> = fields
        .iter()
        .map(|it| {
            RsStructMemberChooserObject::new(parent_name.clone(), parent_icon_kind, it.clone())
        })
        .collect();
    let data = MemberChooserData {
        title: title.to_owned(),
        parent_name: parent_name.unwrap_or_default(),
        parent_icon_kind,
        allow_empty_selection,
        members: arguments
            .iter()
            .enumerate()
            .map(|(index, it)| it.to_item(index as u32))
            .collect(),
    };
    let selected = ui.select_members(data)?;
    Some(
        selected
            .into_iter()
            .filter_map(|index| arguments.get(index))
            .map(|it| it.member.clone())
            .collect(),
    )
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
