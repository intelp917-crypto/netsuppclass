//! What the window draws: the devices of this class and the last picture each
//! one sent.
//!
//! The state is a pure value behind one lock. Sessions write to it and the
//! window reads a snapshot of it, so the drawing code never touches a socket
//! and a test needs no network to check what a session would show.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumbnail {
    pub width: u16,
    pub height: u16,
    /// Red, green, blue, row by row.
    pub rgb: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub last_seen_ms: i64,
    pub thumbnail: Option<Thumbnail>,
}

#[derive(Debug, Clone)]
struct DeviceEntry {
    name: String,
    online: bool,
    last_seen_ms: i64,
    thumbnail: Option<Thumbnail>,
}

#[derive(Debug, Default)]
pub struct ClassroomState {
    devices: HashMap<String, DeviceEntry>,
}

impl ClassroomState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a device or update the fields a session knows. A second call for
    /// the same id updates the row instead of adding another.
    pub fn upsert(&mut self, id: &str, name: &str, online: bool, last_seen_ms: i64) {
        let entry = self.devices.entry(id.to_string()).or_insert(DeviceEntry {
            name: name.to_string(),
            online,
            last_seen_ms,
            thumbnail: None,
        });
        entry.name = name.to_string();
        entry.online = online;
        entry.last_seen_ms = last_seen_ms;
    }

    pub fn set_online(&mut self, id: &str, online: bool) {
        if let Some(entry) = self.devices.get_mut(id) {
            entry.online = online;
        }
    }

    pub fn touch(&mut self, id: &str, at: i64) {
        if let Some(entry) = self.devices.get_mut(id) {
            entry.last_seen_ms = at;
        }
    }

    pub fn set_thumbnail(&mut self, id: &str, thumbnail: Thumbnail) {
        if let Some(entry) = self.devices.get_mut(id) {
            entry.thumbnail = Some(thumbnail);
        }
    }

    /// The devices, sorted the way the window draws them: by name, then id,
    /// so two refreshes never swap two cards for no reason.
    pub fn snapshot(&self) -> Vec<DeviceView> {
        let mut devices: Vec<DeviceView> = self
            .devices
            .iter()
            .map(|(id, entry)| DeviceView {
                id: id.clone(),
                name: entry.name.clone(),
                online: entry.online,
                last_seen_ms: entry.last_seen_ms,
                thumbnail: entry.thumbnail.clone(),
            })
            .collect();
        devices.sort_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then_with(|| left.id.cmp(&right.id))
        });
        devices
    }

    pub fn len(&self) -> usize {
        self.devices.len()
    }

    pub fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Thumbnail {
        Thumbnail {
            width: 2,
            height: 1,
            rgb: vec![1, 2, 3, 4, 5, 6],
        }
    }

    #[test]
    fn a_second_upsert_updates_instead_of_adding() {
        let mut state = ClassroomState::new();
        state.upsert("aa", "ب", false, 1);
        state.upsert("aa", "ب", true, 2);
        assert_eq!(state.len(), 1);
        let devices = state.snapshot();
        assert!(devices[0].online);
        assert_eq!(devices[0].last_seen_ms, 2);
    }

    #[test]
    fn devices_are_sorted_by_name_then_id() {
        let mut state = ClassroomState::new();
        state.upsert("bb", "الف", false, 1);
        state.upsert("aa", "الف", false, 1);
        state.upsert("cc", "ب", false, 1);
        let snapshot = state.snapshot();
        let ids: Vec<&str> = snapshot.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, vec!["aa", "bb", "cc"]);
    }

    #[test]
    fn a_picture_stays_with_its_device() {
        let mut state = ClassroomState::new();
        state.upsert("aa", "الف", true, 1);
        state.upsert("bb", "ب", true, 1);
        state.set_thumbnail("aa", picture());
        let devices = state.snapshot();
        assert_eq!(devices[0].thumbnail, Some(picture()));
        assert_eq!(devices[1].thumbnail, None);
    }

    #[test]
    fn touching_an_unknown_device_changes_nothing() {
        let mut state = ClassroomState::new();
        state.touch("nope", 9);
        state.set_online("nope", true);
        state.set_thumbnail("nope", picture());
        assert!(state.is_empty());
    }

    #[test]
    fn the_snapshot_is_a_copy() {
        let mut state = ClassroomState::new();
        state.upsert("aa", "الف", true, 1);
        let mut devices = state.snapshot();
        devices[0].name = "other".to_string();
        assert_eq!(state.snapshot()[0].name, "الف");
    }
}
