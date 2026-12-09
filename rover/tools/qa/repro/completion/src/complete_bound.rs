pub trait Visitor {
    fn visit_str(&self, v: &str) -> usize;
}

pub fn f<V: Visitor>(visitor: V) -> usize {
    visitor.$0("x")
}
