//! `Self::` inside a trait impl must offer the inherent associated functions of the type, not only the
//! trait's items. Rover offers only `default`; rust-analyzer offers `new` first. Seen in libffi-rs, moss,
//! nrf70-rs (`impl Default for X { fn default() -> Self { Self::new() } }`), mwbot (`Self::from_iter`)
//! and oort_client. Run with `--expect new`.

pub struct Builder {
    args: Vec<u32>,
}

impl Builder {
    pub fn new() -> Self {
        Builder { args: Vec::new() }
    }
}

impl Default for Builder {
    fn default() -> Self {
        Self::$0new()
    }
}
