#![no_std]

pub struct Peripherals {
    pub uart0: uart::Uart,
}

pub mod uart {
    pub struct Uart {
        pub base: usize,
    }

    impl Uart {
        pub fn write(&self, byte: u8) -> usize {
            self.base + byte as usize
        }
    }
}
