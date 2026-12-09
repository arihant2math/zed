pub enum Error {
    Partial(Vec<Error>),
    WithDepth { depth: usize, err: Box<Error> },
    Io,
}

impl Clone for Error {
    fn clone(&self) -> Error {
        match *self {
            Error::Partial(ref errs) => Error::Partial(errs.clone()),
            Error::WithDepth { depth, ref err } => Error::WithDepth { depth, err: err.clone() },
            Error::Io => Error::Io,
        }
    }
}
