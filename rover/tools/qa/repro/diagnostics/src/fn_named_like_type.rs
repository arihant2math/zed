pub fn usize(v: &str) -> Result<usize, ()> {
    v.parse().map_err(|_| ())
}
