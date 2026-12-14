#![no_std]

pub use pac;

#[cfg(board_v2)]
pub const BOARD: &str = env!("BOARD_NAME");

/// Takes the peripherals of the chip.
pub fn init() -> pac::Peripherals {
    pac::Peripherals {
        uart0: pac::uart::Uart { base: 0x4000_0000 },
    }
}
