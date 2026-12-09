//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/structure/RsVisibilitySorter.kt

use std::cmp::Ordering;

use rover_base::bundle::RsBundle;
use rover_base::icons::RsIcons;
use rover_core::psi::ext::RsVisibility;
use rover_db::RoverDb;

use crate::structure::{ActionPresentationData, RsStructureViewElement, Sorter};

/// Sorts the structure view nodes by visibility: public, restricted, private, then the elements
/// without a visibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RsVisibilitySorter;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Order {
    Public,
    Restricted,
    Private,
    Unknown,
}

impl Order {
    fn from_visibility(vis: &RsVisibility) -> Order {
        match vis {
            RsVisibility::Public => Order::Public,
            RsVisibility::Private => Order::Private,
            RsVisibility::Restricted(_) => Order::Restricted,
        }
    }
}

impl RsVisibilitySorter {
    pub const ID: &str = "STRUCTURE_VIEW_VISIBILITY_SORTER";

    fn get_ordering(&self, db: &RoverDb, x: &RsStructureViewElement) -> Order {
        todo!()
    }
}

impl Sorter for RsVisibilitySorter {
    fn presentation(&self) -> ActionPresentationData {
        ActionPresentationData::new(
            RsBundle::message("structure.view.sort.visibility", &[]),
            None,
            Some(RsIcons::VISIBILITY_SORT),
        )
    }

    fn name(&self) -> &'static str {
        RsVisibilitySorter::ID
    }

    fn compare(
        &self,
        db: &RoverDb,
        a: &RsStructureViewElement,
        b: &RsStructureViewElement,
    ) -> Ordering {
        self.get_ordering(db, a).cmp(&self.get_ordering(db, b))
    }

    fn is_visible(&self) -> bool {
        true
    }
}
