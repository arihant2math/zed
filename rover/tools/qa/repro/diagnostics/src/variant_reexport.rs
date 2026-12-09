mod inner {
    pub enum Mode {
        Auto,
        Never,
    }
}

mod reexport {
    pub use super::inner::Mode::{self, Auto, Never};
}

mod user {
    use super::reexport::*;

    pub fn f() -> Mode {
        Auto
    }
}
