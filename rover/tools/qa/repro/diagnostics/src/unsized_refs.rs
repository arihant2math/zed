use std::path::Path;

fn show(dir: Option<&Path>) -> String {
    format!("{:?}", dir)
}

fn slice(bytes: &[u8]) -> String {
    format!("{:?}", bytes)
}

fn take(name: Option<&str>) -> usize {
    name.map_or(0, |n| n.len())
}

pub fn twice(name: Option<&str>) -> usize {
    take(name) + take(name)
}

pub fn custom<T: ?Sized + std::fmt::Debug>(x: &T) -> String {
    format!("{:?}", x)
}

pub fn call(x: &str, y: &dyn std::fmt::Debug) -> String {
    custom(x) + &custom(y)
}
