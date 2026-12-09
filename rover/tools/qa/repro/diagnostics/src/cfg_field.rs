pub struct Entry {
    depth: usize,
    #[cfg(windows)]
    metadata: u64,
}

impl Entry {
    #[cfg(windows)]
    pub fn new(depth: usize, md: u64) -> Entry {
        Entry { depth, metadata: md }
    }

    #[cfg(not(windows))]
    pub fn new(depth: usize) -> Entry {
        Entry {
            depth,
            #[cfg(windows)]
            metadata: 0,
        }
    }
}
