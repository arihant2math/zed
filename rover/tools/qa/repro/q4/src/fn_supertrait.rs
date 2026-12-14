pub trait LayerFn<E, E2>: FnOnce(E) -> E2 + Send {
    fn clone_box(&self) -> Box<dyn LayerFn<E, E2>>;
}

pub fn apply<E, E2>(f: Box<dyn LayerFn<E, E2>>, e: E) -> E2 {
    f(e)
}
