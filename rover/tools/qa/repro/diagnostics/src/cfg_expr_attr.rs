pub enum Kind {
    A,
    #[cfg(windows)]
    W,
}

pub fn arm(k: &Kind) -> &'static str {
    match *k {
        Kind::A => "a",
        #[cfg(windows)]
        Kind::W => "w",
    }
}

pub fn block(v: &[u8]) -> usize {
    #[cfg(windows)]
    {
        v.iter().map(|b| windows_only(b)).sum()
    }

    #[cfg(not(windows))]
    {
        v.len()
    }
}

pub fn stmt(v: &[u8]) -> usize {
    #[cfg(windows)]
    let n = undefined_on_windows(v);
    #[cfg(not(windows))]
    let n = v.len();
    n
}

#[cfg(windows)]
fn imp() {
    use winapi_util::file;
    file::is_hidden(0);
}

fn pair(a: u8, #[cfg(windows)] b: u8) -> u8 {
    a
}

pub fn args(x: u8) -> u8 {
    pair(
        x,
        #[cfg(windows)]
        x,
    )
}
