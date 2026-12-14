#[derive(Default)]
pub struct Config {
    verbose: bool,
    depth: usize,
}

impl From<bool> for Config {
    fn from(verbose: bool) -> Self {
        Self { verbose, ..Self::$0default() }
    }
}
