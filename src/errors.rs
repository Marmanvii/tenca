//! Helpers for turning technical failures into concise, user-facing text.

use std::io::{Error as IoError, ErrorKind};

/// Plain-language reason for an I/O failure, without the OS error number.
pub fn io_problem(err: &IoError) -> String {
    match err.kind() {
        ErrorKind::NotFound => "the file or folder no longer exists".to_string(),
        ErrorKind::PermissionDenied => "permission was denied".to_string(),
        ErrorKind::StorageFull => "the disk is full".to_string(),
        ErrorKind::AlreadyExists => "a file with that name already exists".to_string(),
        ErrorKind::InvalidInput => "the path or file is not valid".to_string(),
        ErrorKind::ConnectionRefused => "the connection was refused".to_string(),
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted => {
            "the connection was closed".to_string()
        }
        ErrorKind::TimedOut => "the operation timed out".to_string(),
        ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof => {
            "the connection ended unexpectedly".to_string()
        }
        ErrorKind::Interrupted => "the operation was interrupted".to_string(),
        ErrorKind::WouldBlock => "the operation could not finish right now".to_string(),
        _ => err.to_string(),
    }
}

/// An action phrase followed by a plain-language I/O reason.
pub fn io_message(action: &str, err: &IoError) -> String {
    format!(
        "{}: {}.",
        action.trim_end_matches(['.', ' ']),
        io_problem(err)
    )
}

/// Friendly description of an HTTP failure that keeps the status and the
/// service's own message, then suggests what to check.
pub fn http_status_message(service: &str, status: u16, detail: &str) -> String {
    let detail = detail.trim().trim_end_matches('.');
    let base = if detail.is_empty() {
        format!("{service} returned HTTP {status}")
    } else {
        format!("{service} returned HTTP {status}: {detail}")
    };
    let hint = match status {
        401 => "Check the API key in Settings.",
        403 => "Check that the API key can use this model and endpoint.",
        404 => "Check the endpoint URL and model name in Settings.",
        408 => "The request timed out. Try again.",
        413 => "The audio clip is too large for this endpoint.",
        429 => "Wait a moment and try again.",
        500..=599 => "The service is having trouble right now; try again in a moment.",
        _ => "",
    };
    if hint.is_empty() {
        format!("{base}.")
    } else {
        format!("{base}. {hint}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_reasons_are_plain_language() {
        let missing = std::io::Error::new(ErrorKind::NotFound, "No such file");
        assert_eq!(io_problem(&missing), "the file or folder no longer exists");
        let denied = std::io::Error::new(ErrorKind::PermissionDenied, "Permission denied");
        assert_eq!(io_problem(&denied), "permission was denied");
        assert_eq!(
            io_message("Couldn't save the meeting", &denied),
            "Couldn't save the meeting: permission was denied."
        );
    }

    #[test]
    fn http_failures_keep_status_detail_and_hint() {
        let auth = http_status_message("OpenAI", 401, "Incorrect API key");
        assert!(auth.contains("HTTP 401"), "{auth}");
        assert!(auth.contains("Incorrect API key"), "{auth}");
        assert!(auth.contains("Check the API key in Settings."), "{auth}");
        let down = http_status_message("Deepgram", 503, "");
        assert!(down.contains("HTTP 503"), "{down}");
        assert!(down.contains("try again"), "{down}");
        let other = http_status_message("OpenAI", 400, "Bad request");
        assert_eq!(other, "OpenAI returned HTTP 400: Bad request.");
    }
}
