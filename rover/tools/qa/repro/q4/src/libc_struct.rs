// Built-in attributes reached by path: libc 0.2.191 declares every struct through
// `s! { pub struct rlimit { .. } }`, whose expansion carries `#[::core::prelude::v1::derive(..)]`.
// Items with such an attribute vanish (and `derive` itself is unresolved), so `libc::stat`,
// `libc::timespec`, `libc::rlimit`, ... are unresolved (tokio, rayon).
pub fn no_core_dumps() -> libc::rlimit {
    libc::rlimit { rlim_cur: 0, rlim_max: 0 } // Unresolved reference: `rlimit`
}

pub fn size(s: &libc::stat) -> libc::off_t {
    s.st_size // Unresolved reference: `stat`
}

#[::core::prelude::v1::derive(Clone, Copy, Debug)] // Unresolved reference: `derive`
pub struct Plain {
    pub a: u32,
}

pub fn plain() -> Plain {
    Plain { a: 1 } // Unresolved reference: `Plain`
}
