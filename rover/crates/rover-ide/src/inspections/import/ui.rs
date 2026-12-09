//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/import/ui.kt

use std::cell::RefCell;
use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_base::icons::{RsIcon, RsIcons};
use rover_base::openapiext::is_unit_test_mode;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::import::ImportCandidate;
use rover_core::presentation::get_presentation;
use rover_db::RoverDb;

thread_local! {
    static MOCK: RefCell<Option<Arc<dyn ImportItemUi>>> = const { RefCell::new(None) };
}

/// Lets the user choose one of several items to import, IntelliJ-Rust's popup with the list of
/// the candidates.
///
/// The UI of the editor registers itself as the `dyn ImportItemUi` service of the database.
pub trait ImportItemUi: Send + Sync {
    /// The candidate the user chose, `None` if the user dismissed the chooser.
    fn choose_item(&self, db: &RoverDb, items: &[ImportCandidate]) -> Option<ImportCandidate>;
}

/// Asks the user which of `items` to import. In unit tests the UI set by
/// [`with_mock_import_item_ui`] answers.
pub fn show_items_to_import_chooser(
    db: &RoverDb,
    items: &[ImportCandidate],
) -> Option<ImportCandidate> {
    let ui = if is_unit_test_mode() {
        let mock = MOCK.with(|mock| mock.borrow().clone());
        if mock.is_none() {
            let paths: Vec<_> = items.iter().map(|it| it.info.use_path()).collect();
            tracing::error!(
                "Multiple items: {paths:?}. You should set mock ui via `with_mock_import_item_ui`"
            );
        }
        mock
    } else {
        db.try_service::<dyn ImportItemUi>()
    };
    ui?.choose_item(db, items)
}

pub fn with_mock_import_item_ui(mock_ui: Arc<dyn ImportItemUi>, action: impl FnOnce()) {
    struct ResetMock;

    impl Drop for ResetMock {
        fn drop(&mut self) {
            MOCK.with(|mock| *mock.borrow_mut() = None);
        }
    }

    MOCK.with(|mock| *mock.borrow_mut() = Some(mock_ui));
    let _reset = ResetMock;
    action();
}

/// What the chooser shows for an import candidate, IntelliJ-Rust's `RsImportCandidateCellRenderer`
/// together with the text and the icon of the popup step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportCandidatePresentation {
    /// The path the item is imported by.
    pub text: String,
    pub icon: RsIcon,
    pub item_name: String,
    /// The module or the crate the item is in, in parentheses.
    pub container_text: String,
    /// The crate of the item, if it is not a part of the workspace.
    pub location: Option<ImportCandidateLocation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportCandidateLocation {
    pub text: String,
    pub icon: RsIcon,
}

impl ImportCandidatePresentation {
    pub fn new(db: &RoverDb, candidate: &ImportCandidate) -> ImportCandidatePresentation {
        ImportCandidatePresentation {
            text: candidate.info.use_path().to_owned(),
            icon: get_presentation(db, &candidate.item)
                .icon
                .unwrap_or(RsIcons::RUST_FILE),
            item_name: candidate.item_name().to_string(),
            container_text: import_candidate_container_text(candidate),
            location: import_candidate_location(candidate),
        }
    }
}

/// The text `(container)` shown after the item name.
pub fn import_candidate_container_text(candidate: &ImportCandidate) -> String {
    let container = match candidate.path.as_slice() {
        [single] => single.to_string(),
        path => {
            let container = path[..path.len().saturating_sub(1)].join("::");
            container
                .strip_prefix("crate::")
                .map(str::to_owned)
                .unwrap_or(container)
        }
    };
    format!("({container})")
}

pub fn import_candidate_location(candidate: &ImportCandidate) -> Option<ImportCandidateLocation> {
    let crate_ = &candidate.crate_;
    let icon = match crate_.origin() {
        PackageOrigin::Stdlib | PackageOrigin::StdlibDependency => RsIcons::RUST,
        PackageOrigin::Dependency => RsIcons::CRATE,
        PackageOrigin::Workspace => return None,
    };
    Some(ImportCandidateLocation {
        text: crate_.norm_name(),
        icon,
    })
}

/// The title of the chooser.
pub fn item_to_import_popup_title() -> String {
    RsBundle::message("popup.title.item.to.import", &[])
}
