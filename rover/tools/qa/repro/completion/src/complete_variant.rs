mod kinds {
    pub enum Mode {
        Auto,
        Never,
    }
}

use self::kinds::Mode;

pub fn f(m: Mode) -> u8 {
    match m {
        Mode::$0 => 0,
        _ => 1,
    }
}
