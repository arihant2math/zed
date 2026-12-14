// bitflags 2.x: the inherent methods of the generated struct (`contains`, `insert`, `bits`, ...) and
// its operator/fmt trait impls are missing. Hover on `contains` is empty; in helix, where
// `itertools` is a dependency, the call resolves to `Itertools::contains(&mut self)` instead and
// reports "Cannot borrow immutable local variable as mutable".
use bitflags::bitflags;

bitflags! {
    #[derive(Debug, PartialOrd, Ord, PartialEq, Eq, Clone, Copy, Hash)]
    pub struct Mods: u8 { // E0277 `Self` doesn't implement `LowerHex` (required by {:#x})
        const SHIFT = 0b01;
        const CONTROL = 0b10;
    }
}

pub fn has_both(m: Mods) -> bool {
    m.contains(Mods::SHIFT | Mods::CONTROL)
}

pub fn shift(m: Mods) -> Mods {
    let mut out = Mods::empty();
    if m.contains(Mods::SHIFT) {
        out.insert(Mods::SHIFT);
    }
    out
}

pub struct Event {
    pub mods: Mods,
}

pub fn ctrl_shift() -> Event {
    Event { mods: Mods::SHIFT | Mods::CONTROL }
}
