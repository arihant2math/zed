pub fn pause() -> Result<u32, std::num::ParseIntError> {
    std::thread::sleep(std::time::Duration::from_millis(1));
    "1".parse()
}
