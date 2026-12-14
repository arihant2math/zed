//! Doc tests that rustdoc compiles fine (`cargo test --doc`) but rover reports errors in.

/// Hidden setup pulled in with `include!` (diesel does this in almost every doc test):
///
/// ```
/// # include!("doctest_setup.rs");
/// # fn main() {
/// let conn = establish_connection(); // Unresolved reference: `establish_connection`
/// assert_eq!(conn.len(), 3);
/// # }
/// ```
pub fn with_setup() {}

macro_rules! must_use {
    ($($name:ident #[$expr:meta])*) => {$(
        /// A doc comment in a `macro_rules!` body is a template completed by `#[$expr]` (rayon
        /// `src/compile_fail/must_use.rs`):
        ///
        /// ```
        /// let v: Vec<u32> = (0..3).collect();
        /// let _ =
        #[$expr]
        /// ```
        ///
        /// Now trigger the lint. // Unresolved reference: `Now`, `trigger`, `the`, `lint`
        ///
        /// ```compile_fail
        /// #![deny(unused_must_use)]
        /// let v: Vec<u32> = (0..3).collect();
        #[$expr]
        /// ```
        pub mod $name {}
    )*}
}

must_use! {
    iter #[doc = "v.iter();"]
}
