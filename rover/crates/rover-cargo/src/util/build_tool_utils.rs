//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/buildtool/Utils.kt

use std::sync::Arc;

use rover_base::user_data::{Key, UserDataMap};

use crate::toolchain::CargoCommandLine;

/// A transformation of a Cargo command line applied right before it is run.
pub type CargoPatch = Arc<dyn Fn(CargoCommandLine) -> CargoCommandLine + Send + Sync>;

static CARGO_PATCHES: Key<Vec<CargoPatch>> = Key::new("CARGO.PATCHES");

/// Access to the patches registered for an execution, stored in its user data.
pub trait BuildToolUtilsUserDataExt {
    fn cargo_patches(&self) -> Vec<CargoPatch>;

    fn set_cargo_patches(&self, value: Vec<CargoPatch>);

    fn add_cargo_patch(&self, patch: CargoPatch);
}

impl BuildToolUtilsUserDataExt for UserDataMap {
    fn cargo_patches(&self) -> Vec<CargoPatch> {
        self.get_or_insert_with(&CARGO_PATCHES, Vec::new)
            .as_ref()
            .clone()
    }

    fn set_cargo_patches(&self, value: Vec<CargoPatch>) {
        self.put(&CARGO_PATCHES, value);
    }

    fn add_cargo_patch(&self, patch: CargoPatch) {
        let mut patches = self.cargo_patches();
        patches.push(patch);
        self.set_cargo_patches(patches);
    }
}

/// Applies `patches` to `command_line` in order.
pub fn apply_cargo_patches(
    command_line: CargoCommandLine,
    patches: &[CargoPatch],
) -> CargoCommandLine {
    patches
        .iter()
        .fold(command_line, |command_line, patch| patch(command_line))
}

#[cfg(test)]
mod tests {
    use camino::Utf8PathBuf;

    use super::*;

    #[test]
    fn patches() {
        let user_data = UserDataMap::new();
        assert!(user_data.cargo_patches().is_empty());
        user_data.add_cargo_patch(Arc::new(|it: CargoCommandLine| {
            it.prepend_argument("--release")
        }));
        user_data.add_cargo_patch(Arc::new(|it: CargoCommandLine| {
            it.with_positional_argument("--nocapture")
        }));

        let command_line = CargoCommandLine::new("test", Utf8PathBuf::from("/my-crate"));
        let patched = apply_cargo_patches(command_line, &user_data.cargo_patches());
        assert_eq!(
            patched.additional_arguments,
            ["--release", "--", "--nocapture"]
        );
    }
}
