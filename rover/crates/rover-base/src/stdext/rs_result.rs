//! Ported from intellij-rust: src/main/kotlin/org/rust/stdext/RsResult.kt

/// A plain [`Result`]; its combinators (`map`, `map_err`, `and_then`, `or_else`,
/// `unwrap_or_else`, `ok`, `err`) cover everything callers need.
pub type RsResult<T, E> = Result<T, E>;

pub trait RsResultExt<T> {
    #[allow(clippy::result_unit_err)]
    fn to_result(self) -> Result<T, ()>;
}

impl<T> RsResultExt<T> for Option<T> {
    fn to_result(self) -> Result<T, ()> {
        self.ok_or(())
    }
}
