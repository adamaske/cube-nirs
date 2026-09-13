use serde::{Serialize, Serializer};

/// The error every `#[tauri::command]` returns: a user-facing sentence,
/// serialized as a plain string.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    Message(String),
}

impl AppError {
    pub fn msg(message: impl Into<String>) -> AppError {
        AppError::Message(message.into())
    }
}

impl From<String> for AppError {
    fn from(message: String) -> AppError {
        AppError::Message(message)
    }
}

impl From<tauri::Error> for AppError {
    fn from(e: tauri::Error) -> AppError {
        AppError::Message(e.to_string())
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

/// Log the error and pass the `Result` through unchanged.
pub trait LogErr<T> {
    fn log_err(self, context: &str) -> Self;
}

impl<T, E: std::fmt::Display> LogErr<T> for Result<T, E> {
    fn log_err(self, context: &str) -> Self {
        if let Err(ref e) = self {
            tracing::error!("{context}: {e}");
        }
        self
    }
}

/// Log the raw error and replace it with a user-facing message.
pub trait LogErrMap<T> {
    fn log_err_map(self, context: &str, user_msg: &str) -> Result<T, AppError>;
}

impl<T, E: std::fmt::Display> LogErrMap<T> for Result<T, E> {
    fn log_err_map(self, context: &str, user_msg: &str) -> Result<T, AppError> {
        self.map_err(|e| {
            tracing::error!("{context}: {e}");
            AppError::msg(user_msg)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_as_the_plain_sentence() {
        let json =
            serde_json::to_string(&AppError::msg("Choose a project directory first.")).unwrap();
        assert_eq!(json, "\"Choose a project directory first.\"");
    }

    #[test]
    fn log_err_map_replaces_the_message() {
        let raw: Result<(), String> = Err("EACCES".into());
        assert_eq!(
            raw.log_err_map("ctx", "Not writable."),
            Err(AppError::msg("Not writable."))
        );
        let passthrough: Result<u8, String> = Ok(1);
        assert_eq!(passthrough.log_err("ctx"), Ok(1));
    }
}
