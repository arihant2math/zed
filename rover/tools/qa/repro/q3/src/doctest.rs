/// Opens the thing.
///
/// ```
/// use rover_qa_q3::doctest::open;
/// let n = open("a");
/// assert_eq!(n, 1);
/// assert_eq!(n.checked_add(1), Some(2));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn open(_name: &str) -> u32 {
    1
}

/// ```
/// use std::collections::HashMap;
/// let mut m = HashMap::new();
/// m.insert(1, 2);
/// let mut it = m.values();
/// assert_eq!(it.next(), Some(&2));
/// ```
pub fn values() {}

/// ```
/// # #[cfg(unix)] {
/// use std::ffi::{OsStr, OsString};
/// use std::os::unix::ffi::OsStringExt;
///
/// let s = OsString::from_vec(vec![b'H', b'i']);
/// let mut itr = s.as_encoded_bytes().iter();
/// assert_eq!(itr.next(), Some(&b'H'));
/// # }
/// ```
pub fn raw() {}

/// ```
/// use rover_qa_q3::doctest::Flag;
/// let f = Flag::On;
/// assert!(matches!(f, Flag::On));
/// ```
pub enum Flag {
    On,
    Off,
}
