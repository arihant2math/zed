//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/util/InstallUtils.kt

/// The result of downloading a toolchain component, with a user-facing error message on failure.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DownloadResult<T> {
    Ok(T),
    Err(String),
}

impl<T> DownloadResult<T> {
    pub fn is_ok(&self) -> bool {
        matches!(self, DownloadResult::Ok(_))
    }

    pub fn ok(self) -> Option<T> {
        match self {
            DownloadResult::Ok(value) => Some(value),
            DownloadResult::Err(_) => None,
        }
    }

    pub fn err(&self) -> Option<&str> {
        match self {
            DownloadResult::Ok(_) => None,
            DownloadResult::Err(error) => Some(error),
        }
    }

    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> DownloadResult<U> {
        match self {
            DownloadResult::Ok(value) => DownloadResult::Ok(f(value)),
            DownloadResult::Err(error) => DownloadResult::Err(error),
        }
    }
}

impl<T> From<DownloadResult<T>> for Result<T, String> {
    fn from(result: DownloadResult<T>) -> Result<T, String> {
        match result {
            DownloadResult::Ok(value) => Ok(value),
            DownloadResult::Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_result() {
        let ok: DownloadResult<i32> = DownloadResult::Ok(1);
        assert!(ok.is_ok());
        assert_eq!(ok.err(), None);
        assert_eq!(ok.clone().map(|it| it + 1), DownloadResult::Ok(2));
        assert_eq!(ok.ok(), Some(1));

        let err: DownloadResult<i32> = DownloadResult::Err("rustup failed".to_owned());
        assert!(!err.is_ok());
        assert_eq!(err.err(), Some("rustup failed"));
        assert_eq!(err.clone().map(|it| it + 1).err(), Some("rustup failed"));
        assert_eq!(Result::from(err), Err::<i32, _>("rustup failed".to_owned()));
    }
}
