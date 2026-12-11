use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// Why catalogs could not be loaded.
///
/// Errors from [`Catalogs::load`](crate::Catalogs::load) name the file or directory at fault;
/// errors from [`Catalog::parse`](crate::Catalog::parse) have no path, since they come from bytes.
#[derive(Debug)]
pub struct Error {
    path: Option<PathBuf>,
    kind: ErrorKind,
}

/// What went wrong, without the path.
#[derive(Debug)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The catalog directory does not exist or is not a directory.
    NotADirectory,
    /// A file or directory could not be read.
    Io(io::Error),
    /// The bytes are not a valid `.mo` file, such as a wrong magic number or an offset past the
    /// end of the file.
    Malformed(String),
    /// The catalog declares a character set other than UTF-8.
    Charset(String),
    /// The `Plural-Forms` header could not be parsed.
    PluralForms(String),
}

impl Error {
    pub(crate) const fn new(kind: ErrorKind) -> Self {
        Self { path: None, kind }
    }

    pub(crate) fn malformed(reason: impl Into<String>) -> Self {
        Self::new(ErrorKind::Malformed(reason.into()))
    }

    pub(crate) fn io(path: &Path, error: io::Error) -> Self {
        Self::new(ErrorKind::Io(error)).at(path)
    }

    pub(crate) fn at(mut self, path: &Path) -> Self {
        self.path = Some(path.to_path_buf());
        self
    }

    /// The file or directory the error is about, when known.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// What went wrong.
    #[must_use]
    pub const fn kind(&self) -> &ErrorKind {
        &self.kind
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotADirectory => f.write_str("the catalog directory does not exist"),
            Self::Io(error) => write!(f, "can't be read: {error}"),
            Self::Malformed(reason) => write!(f, "is not a valid .mo file: {reason}"),
            Self::Charset(charset) => write!(
                f,
                "uses the character set `{charset}`, but only UTF-8 catalogs are supported (convert it with `msgconv --to-code=UTF-8`)"
            ),
            Self::PluralForms(reason) => write!(f, "has an invalid Plural-Forms header: {reason}"),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.path {
            Some(path) => write!(f, "{}: {}", path.display(), self.kind),
            None => write!(f, "the catalog {}", self.kind),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            ErrorKind::Io(error) => Some(error),
            _ => None,
        }
    }
}
