//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CratesIoApi.kt

use std::cell::RefCell;

use rover_db::RoverDb;
use rover_syntax::toml_syntax::TomlKeySegment;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SearchResult {
    pub crates: Vec<CrateDescription>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CrateInfoResult {
    #[serde(rename = "crate")]
    pub crate_: CrateDescription,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CrateDescription {
    pub name: String,
    pub max_version: String,
}

impl CrateDescription {
    pub fn dependency_line(&self) -> String {
        format!("{} = \"{}\"", self.name, self.max_version)
    }
}

/// Searches crates.io for crates matching the text of `key`.
pub fn search_crate(db: &RoverDb, key: &TomlKeySegment) -> Vec<CrateDescription> {
    todo!()
}

/// The latest version of the crate named by `key` on crates.io.
pub fn get_crate_last_version(db: &RoverDb, key: &TomlKeySegment) -> Option<String> {
    todo!()
}

/// Requests `https://crates.io/api/v1/{path}`, notifying the user if the request or the
/// parsing of the response fails.
fn request_crates_io<T: DeserializeOwned>(db: &RoverDb, path: &str) -> Option<T> {
    todo!()
}

thread_local! {
    static MOCK: RefCell<Option<Vec<CrateDescription>>> = const { RefCell::new(None) };
}

/// Runs `action` with crates.io searches answered by `mock`.
pub fn with_mocked_crate_search(mock: Vec<CrateDescription>, action: impl FnOnce()) {
    struct ResetMock;

    impl Drop for ResetMock {
        fn drop(&mut self) {
            MOCK.with_borrow_mut(|it| *it = None);
        }
    }

    MOCK.with_borrow_mut(|it| *it = Some(mock));
    let _reset = ResetMock;
    action();
}
