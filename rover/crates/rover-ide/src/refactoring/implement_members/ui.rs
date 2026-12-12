//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/implementMembers/ui.kt

use std::hash::{Hash, Hasher};

use rover_base::bundle::RsBundle;
use rover_base::icons::IconKind;
use rover_core::presentation::PresentationInfoExt;
use rover_core::psi::ext::{
    AnyRsAbstractable, RsAbstractable, RsNamedElement, RsTraitItemExt, TraitImplementationInfo,
};
use rover_db::RoverDb;

use crate::framework::refactoring::{MemberChooserData, MemberChooserItem, TraitMemberChooserUi};

/// A trait member offered by the "Implement members" chooser.
#[derive(Debug, Clone)]
pub struct RsTraitMemberChooserMember {
    pub member: AnyRsAbstractable,
    text: String,
}

impl RsTraitMemberChooserMember {
    pub fn new(db: &RoverDb, member: AnyRsAbstractable) -> RsTraitMemberChooserMember {
        let text = match &member {
            AnyRsAbstractable::Function(_) | AnyRsAbstractable::TypeAlias(_) => member
                .presentation_info(db)
                .map(|info| info.project_structure_item_text())
                .unwrap_or_default(),
            AnyRsAbstractable::Constant(constant) => {
                let name = member.name(db).unwrap_or_default();
                match constant.type_reference(db) {
                    Some(type_reference) => format!("{name}: {}", type_reference.text(db)),
                    None => format!("{name}: null"),
                }
            }
        };
        RsTraitMemberChooserMember { member, text }
    }

    pub fn icon_kind(&self, db: &RoverDb) -> IconKind {
        RsAbstractable::icon(&self.member, db, 0, true).kind
    }

    pub fn text(&self, db: &RoverDb) -> String {
        self.member
            .name(db)
            .map(|name| name.to_string())
            .unwrap_or_default()
    }

    pub fn formatted_text(&self) -> &str {
        &self.text
    }
}

impl PartialEq for RsTraitMemberChooserMember {
    fn eq(&self, other: &RsTraitMemberChooserMember) -> bool {
        self.text == other.text
    }
}

impl Eq for RsTraitMemberChooserMember {}

impl Hash for RsTraitMemberChooserMember {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.text.hash(state);
    }
}

/// Asks the user which of the members of the trait to implement. Returns the chosen members,
/// none if the user cancelled.
pub fn show_trait_member_chooser(
    db: &RoverDb,
    ui: &mut (impl TraitMemberChooserUi + ?Sized),
    impl_info: &TraitImplementationInfo,
) -> Vec<AnyRsAbstractable> {
    let non_implemented: Vec<RsTraitMemberChooserMember> = impl_info
        .declared
        .iter()
        .filter(|it| !impl_info.already_implemented.contains(it))
        .map(|it| RsTraitMemberChooserMember::new(db, it.clone()))
        .collect();
    let members = non_implemented
        .iter()
        .enumerate()
        .map(|(id, it)| MemberChooserItem {
            id: id as u32,
            label: it.formatted_text().to_owned(),
            icon_kind: Some(it.icon_kind(db)),
            selected_by_default: impl_info.missing_implementations.contains(&it.member),
        })
        .collect();
    let data = MemberChooserData {
        title: RsBundle::message("dialog.title.implement.members", &[]),
        parent_name: impl_info.trait_name.to_string(),
        parent_icon_kind: Some(RsTraitItemExt::icon(&impl_info.trait_, db, 0).kind),
        allow_empty_selection: true,
        members,
    };
    ui.choose_trait_members(data)
        .into_iter()
        .map(|index| non_implemented[index].member.clone())
        .collect()
}
