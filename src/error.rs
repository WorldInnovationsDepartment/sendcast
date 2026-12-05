//! The one error shape used by the API, the CLI and the web screens:
//! a stable `code`, the input `path` it concerns, a plain `message` and a `hint`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, schemars::JsonSchema)]
pub struct Problem {
    /// Stable, machine-readable code, for example `text_too_long`.
    pub code: String,
    /// Path of the input concerned, for example `targets[1].text`, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// What is wrong, in plain words.
    pub message: String,
    /// How to fix it, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl Problem {
    pub fn new(code: &str, message: impl Into<String>) -> Problem {
        Problem { code: code.into(), path: None, message: message.into(), hint: None }
    }
    pub fn at(mut self, path: impl Into<String>) -> Problem {
        self.path = Some(path.into());
        self
    }
    pub fn hint(mut self, hint: impl Into<String>) -> Problem {
        self.hint = Some(hint.into());
        self
    }
    /// Prefix the path, so a connector's `text` becomes `targets[2].text`.
    pub fn under(mut self, prefix: &str) -> Problem {
        self.path = Some(match self.path {
            Some(p) if p.starts_with('[') => format!("{prefix}{p}"),
            Some(p) => format!("{prefix}.{p}"),
            None => prefix.to_string(),
        });
        self
    }
}

/// What every operation returns on failure: one or more problems and a kind,
/// which decides the HTTP status and the CLI exit code.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Error {
    pub kind: ErrorKind,
    pub errors: Vec<Problem>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// The input is wrong; the problems say where.
    Invalid,
    /// The thing named does not exist.
    NotFound,
    /// The request conflicts with the current state (editing a target that is publishing).
    Conflict,
    /// No valid session or token.
    Unauthorized,
    /// Too many attempts; wait.
    TooMany,
    /// A platform or the instance itself failed.
    Internal,
}

impl ErrorKind {
    pub fn http_status(self) -> u16 {
        match self {
            ErrorKind::Invalid => 422,
            ErrorKind::NotFound => 404,
            ErrorKind::Conflict => 409,
            ErrorKind::Unauthorized => 401,
            ErrorKind::TooMany => 429,
            ErrorKind::Internal => 500,
        }
    }
}

impl Error {
    pub fn new(kind: ErrorKind, problem: Problem) -> Error {
        Error { kind, errors: vec![problem] }
    }
    pub fn invalid(problems: Vec<Problem>) -> Error {
        Error { kind: ErrorKind::Invalid, errors: problems }
    }
    pub fn not_found(code: &str, message: impl Into<String>) -> Error {
        Error::new(ErrorKind::NotFound, Problem::new(code, message))
    }
    pub fn conflict(problem: Problem) -> Error {
        Error::new(ErrorKind::Conflict, problem)
    }
    pub fn internal(message: impl Into<String>) -> Error {
        Error::new(ErrorKind::Internal, Problem::new("internal", message))
    }
    pub fn with_hint(mut self, hint: impl Into<String>) -> Error {
        if let Some(p) = self.errors.first_mut() {
            p.hint = Some(hint.into());
        }
        self
    }
    pub fn at(mut self, path: impl Into<String>) -> Error {
        if let Some(p) = self.errors.first_mut() {
            p.path = Some(path.into());
        }
        self
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msgs: Vec<String> = self
            .errors
            .iter()
            .map(|p| match &p.path {
                Some(path) => format!("{path}: {}", p.message),
                None => p.message.clone(),
            })
            .collect();
        write!(f, "{}", msgs.join("; "))
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        Error::internal(format!("database: {e}"))
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::internal(format!("file: {e}"))
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Error {
        Error::internal(format!("json: {e}"))
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Collects problems so validation reports all of them at once.
#[derive(Default, Debug)]
pub struct Problems(pub Vec<Problem>);

impl Problems {
    pub fn push(&mut self, p: Problem) {
        self.0.push(p);
    }
    pub fn extend(&mut self, ps: impl IntoIterator<Item = Problem>) {
        self.0.extend(ps);
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// `Ok(())` when nothing was collected, otherwise one `Invalid` error with every problem.
    pub fn into_result(self) -> Result<()> {
        if self.0.is_empty() { Ok(()) } else { Err(Error::invalid(self.0)) }
    }
}
