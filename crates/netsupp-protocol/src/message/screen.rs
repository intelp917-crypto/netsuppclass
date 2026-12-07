//! One picture of the teacher's screen, as the wire carries it.
//!
//! A frame is cut into horizontal tiles so the console can encode the halves
//! on two cores at once; each tile is a complete H.264 access unit of its own
//! small picture, and the tiles are sent together so a student never draws half
//! of one frame and half of the next.

/// The most tiles one screen picture may be cut into. Two halves are what the
/// console sends today; the cap keeps a peer from asking the student to decode
/// an unbounded number of little pictures.
pub const MAX_SCREEN_PARTS: usize = 8;

/// One horizontal tile of the teacher's screen: its own small H.264 picture,
/// and the rows of the whole screen it covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenPart {
    /// The first row of the whole picture this tile covers.
    pub top: u16,
    /// How many rows it covers.
    pub rows: u16,
    /// One H.264 Annex-B access unit.
    pub data: Vec<u8>,
}
