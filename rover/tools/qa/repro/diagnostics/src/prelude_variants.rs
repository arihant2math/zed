pub fn f(x: Option<i32>) -> Result<i32, ()> {
    let Some(y) = x else { return Err(()) };
    if x.is_none() {
        return Ok(0);
    }
    Ok(y)
}
