// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The error returned to the user interface by the commands.
//!
//! A message that the user is meant to read is a **code** plus arguments (`{code: "tree.missing", args: {}}`); the interface
//! translates it with the key `err.<code>` from `locales/`. Errors that come from a library or the operating system have no code
//! and travel as plain text (`Raw`): they are shown as they are.

use serde::ser::{Serialize, SerializeStruct, Serializer};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppError {
    /// Text from a library or the system (not translated).
    Raw(String),
    /// A message for the user: its code (the locale key is `err.<code>`) and the values of its placeholders.
    Coded { code: &'static str, args: BTreeMap<&'static str, String> },
}

impl AppError {
    pub fn code(code: &'static str) -> Self {
        AppError::Coded { code, args: BTreeMap::new() }
    }

    /// Adds the value of the placeholder `{name}`.
    pub fn with(mut self, name: &'static str, value: impl ToString) -> Self {
        if let AppError::Coded { args, .. } = &mut self {
            args.insert(name, value.to_string());
        }
        self
    }

    /// The code, if this error has one.
    pub fn code_of(&self) -> Option<&'static str> {
        match self {
            AppError::Coded { code, .. } => Some(code),
            AppError::Raw(_) => None,
        }
    }
}

impl fmt::Display for AppError {
    /// For logs and tests: the text, or the code with its arguments (the user sees the translation instead).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::Raw(s) => f.write_str(s),
            AppError::Coded { code, args } if args.is_empty() => f.write_str(code),
            AppError::Coded { code, args } => {
                write!(f, "{code}")?;
                for (k, v) in args {
                    write!(f, " {k}={v}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for AppError {}

impl From<String> for AppError {
    fn from(s: String) -> Self {
        AppError::Raw(s)
    }
}

impl From<&str> for AppError {
    fn from(s: &str) -> Self {
        AppError::Raw(s.to_string())
    }
}

impl Serialize for AppError {
    /// `Raw` → a JSON string; `Coded` → `{"code": …, "args": {…}}`.
    fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        match self {
            AppError::Raw(s) => ser.serialize_str(s),
            AppError::Coded { code, args } => {
                let mut st = ser.serialize_struct("AppError", 2)?;
                st.serialize_field("code", code)?;
                st.serialize_field("args", args)?;
                st.end()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coded_error_has_code_and_arguments() {
        let e = AppError::code("loc.sizeMismatch").with("path", "a/b").with("n", 3);
        assert_eq!(e.code_of(), Some("loc.sizeMismatch"));
        assert_eq!(e.to_string(), "loc.sizeMismatch n=3 path=a/b");
        assert_eq!(AppError::from("boom").code_of(), None);
    }

    #[test]
    fn serializes_as_code_or_plain_text() {
        let coded = serde_json::to_string(&AppError::code("tree.missing").with("n", 2)).unwrap();
        assert_eq!(coded, r#"{"code":"tree.missing","args":{"n":"2"}}"#);
        assert_eq!(serde_json::to_string(&AppError::from("boom")).unwrap(), r#""boom""#);
    }
}
