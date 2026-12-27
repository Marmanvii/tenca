//! Helpers for turning technical failures into concise, user-facing text.

use crate::tr;
use std::io::{Error as IoError, ErrorKind};

/// Plain-language reason for an I/O failure, without the OS error number.
pub fn io_problem(err: &IoError) -> String {
    match err.kind() {
        ErrorKind::NotFound => tr!("the file or folder no longer exists"),
        ErrorKind::PermissionDenied => tr!("permission was denied"),
        ErrorKind::StorageFull => tr!("the disk is full"),
        ErrorKind::AlreadyExists => tr!("a file with that name already exists"),
        ErrorKind::InvalidInput => tr!("the path or file is not valid"),
        ErrorKind::ConnectionRefused => tr!("the connection was refused"),
        ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted => {
            tr!("the connection was closed")
        }
        ErrorKind::TimedOut => tr!("the operation timed out"),
        ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof => {
            tr!("the connection ended unexpectedly")
        }
        ErrorKind::Interrupted => tr!("the operation was interrupted"),
        ErrorKind::WouldBlock => tr!("the operation could not finish right now"),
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
        tr!(
            "{service} returned HTTP {status}",
            service = service,
            status = status
        )
    } else {
        tr!(
            "{service} returned HTTP {status}: {detail}",
            service = service,
            status = status,
            detail = detail
        )
    };
    let hint = match status {
        401 => tr!("Check the API key in Settings."),
        403 => tr!("Check that the API key can use this model and endpoint."),
        404 => tr!("Check the endpoint URL and model name in Settings."),
        408 => tr!("The request timed out. Try again."),
        413 => tr!("The audio clip is too large for this endpoint."),
        429 => tr!("Wait a moment and try again."),
        500..=599 => {
            tr!("The service is having trouble right now; try again in a moment.")
        }
        _ => String::new(),
    };
    if hint.is_empty() {
        format!("{base}.")
    } else {
        tr!("{base}. {hint}", base = base, hint = hint)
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
