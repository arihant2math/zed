pub struct P {
    pub a: usize,
}

fn take(a: usize) -> usize {
    a
}

pub fn first(v: Vec<P>) -> usize {
    take(v[0].a)
}
