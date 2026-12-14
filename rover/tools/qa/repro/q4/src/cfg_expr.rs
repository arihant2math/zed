// Two initializers of the same field behind mutually exclusive cfgs.
pub struct Aligned {
    pub align: [u32; 0],
    pub bytes: [u8; 4],
}

pub static ALIGNED: Aligned = Aligned {
    align: [],
    #[cfg(target_endian = "big")]
    bytes: [1, 2, 3, 4],
    #[cfg(target_endian = "little")]
    bytes: [4, 3, 2, 1], // Duplicate field
};

// Call arguments behind mutually exclusive cfgs (nushell `nu-utils/src/locale.rs`).
pub fn locale() -> Option<String> {
    std::env::var("LOCALE").ok().or_else(
        #[cfg(not(test))]
        {
            || Some("en".to_owned())
        },
        #[cfg(test)]
        {
            || Some("en_US".to_owned())
        }, // E0061 This function takes 1 parameter but 2 parameters were supplied
    )
}
