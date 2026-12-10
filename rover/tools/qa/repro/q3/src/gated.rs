use std::fmt;

#[derive(Debug)]
pub struct Lagged(pub u64);

impl fmt::Display for Lagged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "lagged by {}", self.0)
    }
}

impl std::error::Error for Lagged {}

pub fn describe(l: &Lagged) -> String {
    l.to_string()
}
