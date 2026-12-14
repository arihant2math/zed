// `I` is only constrained through the `IntoIter = I` binding of an `impl Trait` argument.
pub struct Wrap<I>(I);

impl<I: Iterator> Wrap<I> {
    pub fn new(iter: impl IntoIterator<IntoIter = I>) -> Self {
        Wrap(iter.into_iter())
    }
}

impl<I: Iterator> Iterator for Wrap<I> {
    type Item = I::Item;
    fn next(&mut self) -> Option<I::Item> {
        self.0.next()
    }
}

pub enum Arg {
    Receiver(bool),
    Typed(String),
}

fn takes_ref(_: &String) -> bool {
    true
}

pub fn typed(args: &[Arg]) -> Vec<bool> {
    Wrap::new(args.iter())
        .map(|arg| match arg {
            Arg::Receiver(r) => *r,
            Arg::Typed(t) => takes_ref(t), // E0308 expected `&String`, found `String`
        })
        .collect()
}
