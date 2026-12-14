//! Parameters and call arguments disabled by `#[cfg]` must not be counted (slint: a method with a
//! parameter gated by a custom cfg; alacritty: a call whose first argument and the matching parameter are
//! both gated by `target_os = "macos"`). Rover: E0061 "This function takes 1 parameter but 0 parameters
//! were supplied" on `handle.register()`, and E0308 on the arguments of `dispatch` (shifted by one). Q4's
//! `repro/q4/src/cfg_expr.rs` has the struct-literal and call-argument variants.

pub struct Handle(u32);

impl Handle {
    fn register(&self, #[cfg(any())] debug_name: &str) -> u32 {
        self.0
    }

    fn dispatch(
        &mut self,
        #[cfg(target_os = "macos")] native_loop: &str,
        buffer: &mut String,
        queue: &mut Vec<u32>,
        event: u32,
    ) {
        buffer.push('x');
        queue.push(event + self.0);
    }
}

pub fn run(handle: &mut Handle, buffer: &mut String, queue: &mut Vec<u32>) -> u32 {
    handle.dispatch(
        #[cfg(target_os = "macos")]
        "loop",
        buffer,
        queue,
        7,
    );
    handle.register()
}
