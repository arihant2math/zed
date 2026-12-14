// `Lines::next` returns `Option<&'a str>` borrowing the text, not the iterator.
use std::str::Lines;

pub struct Data<'t> {
    current: Option<&'t str>,
    rest: Lines<'t>,
}

pub fn new(text: &str) -> Data<'_> {
    let mut lines = text.lines();
    let current = lines.next();
    Data { current, rest: lines } // A value was moved out while it was still borrowed
}
