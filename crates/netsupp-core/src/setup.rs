//! What a computer's role is, and what the first screen and the installer both
//! have to agree on before anything is written.
//!
//! The rules live here, away from the window and away from the installer: a
//! student must bring a six-character class code, a teacher and a technician
//! clear it, and nothing else is a role. `netsupp setup` and the first screen
//! both call this, so a silent install and a person clicking cannot disagree.

use crate::config::{Role, Settings};
use thiserror::Error;

/// The length of a class code.
pub const CODE_LEN: usize = 6;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SetupError {
    #[error("the role must be teacher, student or technician, not {0}")]
    Role(String),
    #[error("a student's class code is exactly six letters or digits")]
    Code,
}

/// Apply a choice to the settings of this computer.
pub fn apply(
    settings: &mut Settings,
    role: &str,
    code: Option<&str>,
    room: Option<&str>,
) -> Result<(), SetupError> {
    let role = match role {
        "teacher" => Role::Teacher,
        "student" => Role::Student,
        "technician" => Role::Technician,
        other => return Err(SetupError::Role(other.to_string())),
    };
    if role == Role::Student {
        let code = code.unwrap_or_default();
        if !is_code(code) {
            return Err(SetupError::Code);
        }
        settings.class_code = Some(code.to_string());
    } else {
        settings.class_code = None;
    }
    settings.room = room.unwrap_or_default().trim().to_string();
    settings.role = Some(role);
    Ok(())
}

/// True when `code` may be a class code: six upper-case letters or digits.
pub fn is_code(code: &str) -> bool {
    code.len() == CODE_LEN
        && code
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use std::path::PathBuf;

    fn settings() -> Settings {
        Settings::at(PathBuf::from("unused"))
    }

    #[test]
    fn a_technician_needs_no_code() {
        let mut settings = settings();
        assert_eq!(apply(&mut settings, "technician", None, None), Ok(()));
        assert_eq!(settings.role, Some(Role::Technician));
        assert_eq!(settings.class_code, None);
    }

    #[test]
    fn the_room_is_saved_and_trimmed() {
        let mut settings = settings();
        apply(&mut settings, "student", Some("ABC123"), Some("  آزمایشگاه ۳  "))
            .expect("a valid room");
        assert_eq!(settings.room, "آزمایشگاه ۳");
    }

    #[test]
    fn a_teacher_needs_no_code() {
        let mut settings = settings();
        assert_eq!(apply(&mut settings, "teacher", None, None), Ok(()));
        assert_eq!(settings.role, Some(Role::Teacher));
        assert_eq!(settings.class_code, None);
    }

    #[test]
    fn a_student_keeps_the_code() {
        let mut settings = settings();
        assert_eq!(apply(&mut settings, "student", Some("ABC123"), None), Ok(()));
        assert_eq!(settings.role, Some(Role::Student));
        assert_eq!(settings.class_code.as_deref(), Some("ABC123"));
    }

    #[test]
    fn a_teacher_choice_clears_an_old_code() {
        let mut settings = settings();
        apply(&mut settings, "student", Some("ABC123"), None).expect("a valid code");
        apply(&mut settings, "teacher", None, None).expect("a teacher");
        assert_eq!(settings.class_code, None);
    }

    #[test]
    fn a_short_code_is_refused() {
        let mut settings = settings();
        assert_eq!(
            apply(&mut settings, "student", Some("ABC"), None),
            Err(SetupError::Code)
        );
        assert_eq!(
            apply(&mut settings, "student", None, None),
            Err(SetupError::Code)
        );
        assert_eq!(settings.role, None);
    }

    #[test]
    fn a_lower_case_code_is_refused() {
        assert!(!is_code("abc123"));
        assert!(is_code("ABC123"));
    }

    #[test]
    fn an_unknown_role_is_refused() {
        let mut settings = settings();
        assert_eq!(
            apply(&mut settings, "admin", None, None),
            Err(SetupError::Role("admin".to_string()))
        );
        assert_eq!(settings.role, None);
    }
}
