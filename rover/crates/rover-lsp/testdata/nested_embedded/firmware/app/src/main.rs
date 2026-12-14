#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, Ordering};

static TICKS: AtomicU32 = AtomicU32::new(0);

#[cfg(target_arch = "arm")]
pub fn tick() -> usize {
    let peripherals = hal::init();
    TICKS.fetch_add(1, Ordering::Relaxed);
    peripherals.uart0.write(hal::BOARD.len() as u8)
}

#[cfg(not(target_arch = "arm"))]
pub fn tick() -> usize {
    "only on the host"
}

#[cfg(not(board_v2))]
const _: u8 = "without the `--cfg` of the target rustflags";

#[cfg(not(target_feature = "mve"))]
const _: u8 = "without the `target-cpu` of the target rustflags";

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}
