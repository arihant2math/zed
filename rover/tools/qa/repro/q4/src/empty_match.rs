use std::convert::Infallible;

pub fn never(x: Infallible) -> u32 {
    match x {}
}

pub fn unwrap(r: Result<u32, Infallible>) -> u32 {
    match r {
        Ok(v) => v,
        Err(e) => match e {},
    }
}

pub enum Void {}

pub fn void(v: Void) -> String {
    match v {}
}
