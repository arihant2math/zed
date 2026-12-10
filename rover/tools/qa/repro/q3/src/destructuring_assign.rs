pub fn split(mut rest: Vec<u8>, keys: &[u8]) -> usize {
    let mut total = 0;
    for k in keys {
        let evens;
        (evens, rest) = rest.into_iter().partition::<Vec<u8>, _>(|&a| a == *k);
        total += evens.len();
    }
    total
}
