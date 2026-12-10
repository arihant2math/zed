use std::sync::Arc;

pub struct Tail {
    pub rx: usize,
}

fn take(a: usize) -> usize {
    a
}

pub fn shared(a: Arc<Tail>) -> usize {
    take(a.rx)
}
