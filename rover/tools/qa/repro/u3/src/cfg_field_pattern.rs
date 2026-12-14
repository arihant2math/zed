//! Outer attributes on the fields of a struct pattern (`let S { a, #[cfg(..)] b } = ..;`, used with
//! `#[cfg]` in typst-cli): rover's parser does not accept them and reports `'#' unexpected`, `':' expected,
//! got '('`, then E0026 "Extra field found in the struct pattern: `unix`", E0025 and E0416 for every
//! attributed field (typst-cli: 62 errors in one function).

struct Settings {
    home: u32,
    #[cfg(unix)]
    cache_dir: u32,
    #[cfg(not(unix))]
    app_data: u32,
}

fn total(settings: &Settings) -> u32 {
    let Settings {
        home,
        #[cfg(unix)]
        cache_dir,
        #[cfg(not(unix))]
        app_data,
    } = settings;
    #[cfg(unix)]
    return home + cache_dir;
    #[cfg(not(unix))]
    return home + app_data;
}
