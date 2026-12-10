# Run configuration producer fixtures

Rover's versions of `src/test/resources/org/rust/cargo/runconfig/producers/fixtures` of
intellij-rust. They differ from the originals in the `command` of `cargo test` and `cargo bench`
configurations only:

- Test name filters follow `--` (`test --lib -- foo::test_foo --exact` instead of
  `test --lib foo::test_foo -- --exact`, RUST-19638), and configurations without a filter pass
  none instead of an empty `""` one.
- Doctest filters name the owner of the doctest (`--doc -- foo`), or the crate root file for
  doctests of the crate root module (`--doc -- src/lib.rs`), instead of
  `--doc "foo\ (line\ 2)"`: rustdoc splits test filters on whitespace, so a filter naming the line
  of a doctest selects unrelated doctests or none (RUST-16484, RUST-17515).
- `--exact` precedes `--ignored`.
