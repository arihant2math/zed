use camino::{Utf8Path, Utf8PathBuf};
use serde_json::Value;
use tempfile::TempDir;

/// Target specification fields which used to be strings and are integers in current `rustc`.
const LEGACY_INTEGER_FIELDS: [&str; 2] = ["target-pointer-width", "target-c-int-width"];

/// Target specification fields which current `rustc` rejects.
const REMOVED_FIELDS: [&str; 1] = ["default-adjusted-cabi"];

/// The build targets of a project where custom target specifications (`*.json` files) are
/// replaced with copies in the format current `rustc` accepts, so that old specifications, which
/// are still widespread, can be used to query the target.
#[derive(Debug)]
pub struct NormalizedBuildTargets {
    targets: Vec<String>,
    _directory: Option<TempDir>,
}

impl NormalizedBuildTargets {
    pub fn new(build_targets: &[String]) -> NormalizedBuildTargets {
        let mut directory = None;
        let targets = build_targets
            .iter()
            .map(|target| {
                if !target.ends_with(".json") {
                    return target.clone();
                }
                let directory = directory.get_or_insert_with(|| TempDir::new().ok());
                directory
                    .as_ref()
                    .and_then(|directory| {
                        normalize_target_spec(
                            Utf8Path::new(target),
                            Utf8Path::from_path(directory.path())?,
                        )
                    })
                    .map_or_else(|| target.clone(), Utf8PathBuf::into_string)
            })
            .collect();
        NormalizedBuildTargets {
            targets,
            _directory: directory.flatten(),
        }
    }

    pub fn as_slice(&self) -> &[String] {
        &self.targets
    }
}

/// Writes a copy of the custom target specification `spec` to `directory` with the legacy fields
/// converted to integers. Returns `None` if the specification cannot be read or is not an object.
fn normalize_target_spec(spec: &Utf8Path, directory: &Utf8Path) -> Option<Utf8PathBuf> {
    let text = std::fs::read_to_string(spec).ok()?;
    let mut value: Value = serde_json::from_str(&text).ok()?;
    let fields = value.as_object_mut()?;
    for name in LEGACY_INTEGER_FIELDS {
        let Some(Value::String(text)) = fields.get(name) else {
            continue;
        };
        if let Ok(number) = text.parse::<u64>() {
            fields.insert(name.to_owned(), number.into());
        }
    }
    for name in REMOVED_FIELDS {
        fields.remove(name);
    }
    if let Some(Value::Bool(hidden)) = fields.remove("default-hidden-visibility")
        && hidden
    {
        fields.insert("default-visibility".to_owned(), "hidden".into());
    }
    let destination = directory.join(spec.file_name()?);
    std::fs::write(&destination, serde_json::to_vec_pretty(&value).ok()?).ok()?;
    Some(destination)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_integer_fields_are_converted() {
        let dir = TempDir::new().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap();
        let spec = root.join("custom.json");
        std::fs::write(
            &spec,
            r#"{"arch": "aarch64", "target-pointer-width": "64", "target-c-int-width": 32}"#,
        )
        .unwrap();

        let targets = NormalizedBuildTargets::new(&["wasm32".to_owned(), spec.to_string()]);
        let [builtin, custom] = targets.as_slice() else {
            panic!("expected two targets");
        };
        assert_eq!(builtin, "wasm32");
        assert_ne!(custom, spec.as_str());
        let value: Value = serde_json::from_str(&std::fs::read_to_string(custom).unwrap()).unwrap();
        assert_eq!(value["target-pointer-width"], 64);
        assert_eq!(value["target-c-int-width"], 32);
        assert_eq!(value["arch"], "aarch64");
    }

    #[test]
    fn removed_and_renamed_fields_are_converted() {
        let dir = TempDir::new().unwrap();
        let root = Utf8Path::from_path(dir.path()).unwrap();
        let spec = root.join("wasm.json");
        std::fs::write(
            &spec,
            r#"{"arch": "wasm32", "default-adjusted-cabi": "wasm", "default-hidden-visibility": true}"#,
        )
        .unwrap();

        let targets = NormalizedBuildTargets::new(&[spec.to_string()]);
        let value: Value =
            serde_json::from_str(&std::fs::read_to_string(&targets.as_slice()[0]).unwrap())
                .unwrap();
        assert_eq!(value.get("default-adjusted-cabi"), None);
        assert_eq!(value.get("default-hidden-visibility"), None);
        assert_eq!(value["default-visibility"], "hidden");
    }

    #[test]
    fn unreadable_specification_is_kept() {
        let targets = NormalizedBuildTargets::new(&["/nonexistent/spec.json".to_owned()]);
        assert_eq!(targets.as_slice(), ["/nonexistent/spec.json"]);
    }
}
