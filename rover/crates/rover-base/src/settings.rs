//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/settings/RsCodeInsightSettings.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/settings/RsProjectCodeInsightSettings.kt

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ExclusionType {
    #[default]
    ItemsAndMethods,
    Methods,
}

/// A path excluded from auto-import and completion of out-of-scope items. A trailing `::*`
/// excludes everything inside a module.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ExcludedPath {
    pub path: String,
    #[serde(rename = "type")]
    pub type_: ExclusionType,
}

impl ExcludedPath {
    pub fn new(path: impl Into<String>, type_: ExclusionType) -> ExcludedPath {
        ExcludedPath {
            path: path.into(),
            type_,
        }
    }
}

/// Application-wide code insight settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RsCodeInsightSettings {
    pub show_import_popup: bool,
    pub import_out_of_scope_items: bool,
    pub suggest_out_of_scope_items: bool,
    pub add_unambiguous_imports_on_the_fly: bool,
    pub import_on_paste: bool,
    /// `None` stands for [`RsCodeInsightSettings::default_excluded_paths`], so that users who
    /// never changed the list pick up new defaults.
    #[serde(skip_serializing_if = "Option::is_none")]
    excluded_paths: Option<Vec<ExcludedPath>>,
}

impl Default for RsCodeInsightSettings {
    fn default() -> RsCodeInsightSettings {
        RsCodeInsightSettings {
            show_import_popup: false,
            import_out_of_scope_items: true,
            suggest_out_of_scope_items: true,
            add_unambiguous_imports_on_the_fly: false,
            import_on_paste: false,
            excluded_paths: None,
        }
    }
}

impl RsCodeInsightSettings {
    pub fn default_excluded_paths() -> Vec<ExcludedPath> {
        vec![
            // These imports interfere with `RefCell::borrow` & `RefCell::borrow_mut` and methods
            // from them are very rarely needed (mostly inside a `HashMap` implementations).
            // See https://github.com/intellij-rust/intellij-rust/issues/5805
            ExcludedPath::new("std::borrow::Borrow", ExclusionType::Methods),
            ExcludedPath::new("std::borrow::BorrowMut", ExclusionType::Methods),
            ExcludedPath::new("core::borrow::Borrow", ExclusionType::Methods),
            ExcludedPath::new("core::borrow::BorrowMut", ExclusionType::Methods),
            ExcludedPath::new("alloc::borrow::Borrow", ExclusionType::Methods),
            ExcludedPath::new("alloc::borrow::BorrowMut", ExclusionType::Methods),
            // Functions from this module are often suggested instead of `panic!()` macro, also
            // it is always unstable (with a stable alternative - `panic!()` macro).
            // See https://github.com/intellij-rust/intellij-rust/issues/9157
            ExcludedPath::new("core::panicking::*", ExclusionType::ItemsAndMethods),
            // This method is often suggested in completion instead of `unreachable!()` macro,
            // also it is always unstable (with a stable alternative -
            // `core::hint::unreachable_unchecked`)
            ExcludedPath::new(
                "std::intrinsics::unreachable",
                ExclusionType::ItemsAndMethods,
            ),
        ]
    }

    pub fn excluded_paths(&self) -> Vec<ExcludedPath> {
        match &self.excluded_paths {
            Some(paths) => paths.clone(),
            None => RsCodeInsightSettings::default_excluded_paths(),
        }
    }

    pub fn set_excluded_paths(&mut self, value: Vec<ExcludedPath>) {
        self.excluded_paths = if value == RsCodeInsightSettings::default_excluded_paths() {
            None
        } else {
            Some(value)
        };
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct State {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub excluded_paths: Vec<ExcludedPath>,
}

/// Project-level code insight settings, complementing the application-wide
/// [`RsCodeInsightSettings`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RsProjectCodeInsightSettings {
    pub state: State,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excluded_paths_default() {
        let mut settings = RsCodeInsightSettings::default();
        assert!(settings.import_out_of_scope_items);
        assert!(!settings.show_import_popup);
        assert_eq!(
            settings.excluded_paths(),
            RsCodeInsightSettings::default_excluded_paths()
        );
        assert_eq!(settings.excluded_paths()[6].path, "core::panicking::*");

        let custom = vec![ExcludedPath::new("foo::bar", ExclusionType::Methods)];
        settings.set_excluded_paths(custom.clone());
        assert_eq!(settings.excluded_paths(), custom);
        settings.set_excluded_paths(RsCodeInsightSettings::default_excluded_paths());
        assert_eq!(settings, RsCodeInsightSettings::default());
    }

    #[test]
    fn settings_serialization() {
        let mut settings = RsCodeInsightSettings::default();
        assert_eq!(
            serde_json::to_value(&settings).unwrap(),
            serde_json::json!({
                "showImportPopup": false,
                "importOutOfScopeItems": true,
                "suggestOutOfScopeItems": true,
                "addUnambiguousImportsOnTheFly": false,
                "importOnPaste": false,
            })
        );
        settings.set_excluded_paths(vec![ExcludedPath::new("a::b", ExclusionType::Methods)]);
        let json = serde_json::to_string(&settings).unwrap();
        assert!(json.contains(r#""excludedPaths":[{"path":"a::b","type":"Methods"}]"#));
        assert_eq!(
            serde_json::from_str::<RsCodeInsightSettings>(&json).unwrap(),
            settings
        );

        let partial: RsCodeInsightSettings =
            serde_json::from_str(r#"{"importOnPaste": true, "excludedPaths": [{"path": "x"}]}"#)
                .unwrap();
        assert!(partial.import_on_paste);
        assert!(partial.suggest_out_of_scope_items);
        assert_eq!(
            partial.excluded_paths(),
            [ExcludedPath::new("x", ExclusionType::ItemsAndMethods)]
        );

        let project: RsProjectCodeInsightSettings =
            serde_json::from_str(r#"{"excludedPaths": [{"path": "y", "type": "Methods"}]}"#)
                .unwrap();
        assert_eq!(
            project.state.excluded_paths,
            [ExcludedPath::new("y", ExclusionType::Methods)]
        );
        assert_eq!(
            serde_json::to_string(&RsProjectCodeInsightSettings::default()).unwrap(),
            "{}"
        );
    }
}
