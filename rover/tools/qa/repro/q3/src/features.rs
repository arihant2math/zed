#[cfg(feature = "extra")]
pub fn extra() -> u8 {
    1
}

#[cfg(feature = "unstable")]
pub struct Never {
    pub never: u8,
}

pub fn value() -> u8 {
    #[cfg(feature = "extra")]
    {
        extra()
    }
    #[cfg(not(feature = "extra"))]
    {
        0
    }
}
