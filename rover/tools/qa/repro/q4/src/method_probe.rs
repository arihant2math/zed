// Method probing on a `&T` receiver: `T`'s inherent `&self` method matches at the first autoderef
// step and wins over a trait method taking `self` (here `Ord::min` on `&T`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct StateSet(Vec<u32>);

impl StateSet {
    fn min(&self) -> u32 {
        self.0.iter().copied().min().unwrap_or(0)
    }
}

pub fn minimums(parts: &Vec<StateSet>) -> Vec<u32> {
    let mut out = vec![0; parts.len()];
    for (i, p) in parts.iter().enumerate() {
        out[i] = p.min(); // E0308 expected `u32`, found `&StateSet`
    }
    out
}

// `impl Not for &bool` has `Output = bool`.
pub fn is_false(x: &bool) -> bool {
    !x // E0308 expected `bool`, found `&bool`
}

// `char: TryFrom<u8>` comes from the blanket `impl<T, U: Into<T>> TryFrom<U> for T` (`char: From<u8>`),
// next to the explicit `impl TryFrom<u32> for char`.
pub fn byte_char(b: u8) -> char {
    char::try_from(b).unwrap() // E0308 expected `u32`, found `u8`
}
