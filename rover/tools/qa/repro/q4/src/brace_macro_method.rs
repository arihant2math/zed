// A brace-delimited macro call used as the receiver of a method call in tail position.
macro_rules! record {
    ($($k:literal => $v:expr),* $(,)?) => {
        vec![$(($k, $v)),*]
    };
}

pub fn into_len() -> usize {
    record! {
        "left" => 1,
        "right" => 2,
    }
    .len() // '.' unexpected; Unresolved reference: `len`
}
