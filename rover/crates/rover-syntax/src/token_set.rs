use std::fmt;

use crate::green::RawSyntaxKind;

const WORDS: usize = 8;

/// A set of syntax kinds with raw values below [`TokenSet::CAPACITY`], IntelliJ's `TokenSet`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TokenSet([u64; WORDS]);

impl TokenSet {
    pub const CAPACITY: u16 = (WORDS * 64) as u16;

    pub const EMPTY: TokenSet = TokenSet([0; WORDS]);

    /// Panics (at compile time in const contexts) if a kind does not fit into the set.
    pub const fn new(kinds: &[RawSyntaxKind]) -> TokenSet {
        let mut set = TokenSet::EMPTY;
        let mut index = 0;
        while index < kinds.len() {
            set = set.with(kinds[index]);
            index += 1;
        }
        set
    }

    pub const fn with(self, kind: RawSyntaxKind) -> TokenSet {
        assert!(
            kind.0 < TokenSet::CAPACITY,
            "syntax kind does not fit into a TokenSet"
        );
        let mut words = self.0;
        words[(kind.0 / 64) as usize] |= 1 << (kind.0 % 64);
        TokenSet(words)
    }

    pub const fn union(self, other: TokenSet) -> TokenSet {
        let mut words = self.0;
        let mut index = 0;
        while index < WORDS {
            words[index] |= other.0[index];
            index += 1;
        }
        TokenSet(words)
    }

    pub const fn intersection(self, other: TokenSet) -> TokenSet {
        let mut words = self.0;
        let mut index = 0;
        while index < WORDS {
            words[index] &= other.0[index];
            index += 1;
        }
        TokenSet(words)
    }

    pub const fn difference(self, other: TokenSet) -> TokenSet {
        let mut words = self.0;
        let mut index = 0;
        while index < WORDS {
            words[index] &= !other.0[index];
            index += 1;
        }
        TokenSet(words)
    }

    pub const fn contains(&self, kind: RawSyntaxKind) -> bool {
        kind.0 < TokenSet::CAPACITY && self.0[(kind.0 / 64) as usize] & (1 << (kind.0 % 64)) != 0
    }

    pub const fn is_empty(&self) -> bool {
        let mut index = 0;
        while index < WORDS {
            if self.0[index] != 0 {
                return false;
            }
            index += 1;
        }
        true
    }

    pub fn len(&self) -> usize {
        self.0.iter().map(|word| word.count_ones() as usize).sum()
    }

    pub fn iter(&self) -> impl Iterator<Item = RawSyntaxKind> + '_ {
        (0..TokenSet::CAPACITY)
            .map(RawSyntaxKind)
            .filter(|&kind| self.contains(kind))
    }
}

impl fmt::Debug for TokenSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set()
            .entries(self.iter().map(RawSyntaxKind::raw))
            .finish()
    }
}

impl FromIterator<RawSyntaxKind> for TokenSet {
    fn from_iter<I: IntoIterator<Item = RawSyntaxKind>>(kinds: I) -> TokenSet {
        kinds.into_iter().fold(TokenSet::EMPTY, TokenSet::with)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: RawSyntaxKind = RawSyntaxKind::new(0);
    const B: RawSyntaxKind = RawSyntaxKind::new(63);
    const C: RawSyntaxKind = RawSyntaxKind::new(64);
    const D: RawSyntaxKind = RawSyntaxKind::new(511);
    const SET: TokenSet = TokenSet::new(&[A, C]);

    #[test]
    fn membership() {
        assert!(SET.contains(A));
        assert!(SET.contains(C));
        assert!(!SET.contains(B));
        assert!(!SET.contains(D));
        assert!(!SET.contains(RawSyntaxKind::new(600)));
        assert!(TokenSet::EMPTY.is_empty());
        assert_eq!(SET.len(), 2);
    }

    #[test]
    fn set_operations() {
        const OTHER: TokenSet = TokenSet::new(&[B, C, D]);
        const UNION: TokenSet = SET.union(OTHER);
        assert_eq!(UNION.iter().collect::<Vec<_>>(), [A, B, C, D]);
        assert_eq!(SET.intersection(OTHER).iter().collect::<Vec<_>>(), [C]);
        assert_eq!(SET.difference(OTHER).iter().collect::<Vec<_>>(), [A]);
        assert_eq!([A, C].into_iter().collect::<TokenSet>(), SET);
    }
}
