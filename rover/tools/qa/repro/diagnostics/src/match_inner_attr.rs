pub fn f(x: u8) -> u8 {
    match x {
        #![allow(unreachable_patterns)]
        0 => 1,
        _ => 2,
    }
}
