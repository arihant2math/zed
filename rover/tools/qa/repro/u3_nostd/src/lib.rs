//! A `no_std` library whose unit tests use `std` (`#![cfg_attr(not(test), no_std)]`, moss's libkernel,
//! virtio-drivers). Rover analyzes the `#[cfg(test)]` module but evaluates the crate attribute as if
//! `test` were off, so `std` is not in the extern prelude: "Unresolved reference" on `std`, `Mutex`,
//! `HashMap`, `thread`, `vec!` and `println!` below, and downstream wrong method resolution and E0061 in
//! real code (a `Deref` impl from `std::ops` is lost).
#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::vec::Vec;

pub fn sum(values: &[u32]) -> u32 {
    values.iter().sum()
}

pub fn evens(limit: u32) -> Vec<u32> {
    (0..limit).filter(|v| v % 2 == 0).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::thread;

    use super::*;

    #[test]
    fn sums_in_threads() {
        let total = Mutex::new(HashMap::new());
        thread::scope(|s| {
            s.spawn(|| total.lock().unwrap().insert(1, sum(&evens(10))));
        });
        let values: Vec<u32> = vec![1, 2, 3];
        println!("{values:?} {:?}", total.lock().unwrap());
    }
}
