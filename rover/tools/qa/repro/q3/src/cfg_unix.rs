#[cfg(unix)]
pub fn on_unix() -> u8 {
    1
}

pub fn call() -> u8 {
    #[cfg(unix)]
    {
        let n = on_unix();
        n + 1
    }
    #[cfg(not(unix))]
    {
        0
    }
}

#[cfg(target_os = "linux")]
pub fn on_linux() -> u8 {
    on_unix()
}
