//! What a computer's role is, and what the first screen and the installer both
//! have to agree on before anything is written.
//!
//! The rules live here, away from the window and away from the installer: a
//! teacher, a student or a technician, and nothing else. `netsupp setup` and
//! the first screen both call this, so a silent install and a person clicking
//! cannot disagree.

use crate::config::{Role, Settings};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SetupError {
    #[error("the role must be teacher, student or technician, not {0}")]
    Role(String),
}

/// Apply a choice to the settings of this computer.
pub fn apply(settings: &mut Settings, role: &str, room: Option<&str>) -> Result<(), SetupError> {
    let role = match role {
        "teacher" => Role::Teacher,
        "student" => Role::Student,
        "technician" => Role::Technician,
        other => return Err(SetupError::Role(other.to_string())),
    };
    settings.room = room.unwrap_or_default().trim().to_string();
    settings.role = Some(role);
    Ok(())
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
    fn a_technician_needs_no_room() {
        let mut settings = settings();
        assert_eq!(apply(&mut settings, "technician", None), Ok(()));
        assert_eq!(settings.role, Some(Role::Technician));
    }

    #[test]
    fn the_room_is_saved_and_trimmed() {
        let mut settings = settings();
        apply(&mut settings, "student", Some("  آزمایشگاه ۳  ")).expect("a valid room");
        assert_eq!(settings.room, "آزمایشگاه ۳");
    }

    #[test]
    fn a_teacher_needs_nothing_else() {
        let mut settings = settings();
        assert_eq!(apply(&mut settings, "teacher", None), Ok(()));
        assert_eq!(settings.role, Some(Role::Teacher));
    }

    #[test]
    fn an_unknown_role_is_refused() {
        let mut settings = settings();
        assert_eq!(
            apply(&mut settings, "admin", None),
            Err(SetupError::Role("admin".to_string()))
        );
        assert_eq!(settings.role, None);
    }

    #[test]
    fn a_later_choice_replaces_the_first() {
        let mut settings = settings();
        apply(&mut settings, "student", Some("LAB3")).expect("a student");
        apply(&mut settings, "teacher", None).expect("a teacher");
        assert_eq!(settings.role, Some(Role::Teacher));
        assert_eq!(settings.room, "");
    }
}
