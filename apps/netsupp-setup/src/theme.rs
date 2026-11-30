//! The palette every native window draws with.
//!
//! One ink colour, one hairline, one white, and three semantic colours. Anything
//! that needs a new colour gets a token here first — `ui.rs` may not contain a
//! colour literal, and the test at the bottom of this file fails if it does.
//!
//! The same values live in `apps/netsupp-console/src/native.rs` so the installer
//! and the console read as one product.

/// Window background. There is no second tinted surface: cards are white too and
/// are separated by a hairline.
pub const BG: u32 = 0xFFFF_FFFF;
/// Header and footer sit on white as well; only their hairline shows.
pub const BAND: u32 = 0xFFFF_FFFF;
pub const WHITE: u32 = 0xFFFF_FFFF;

/// Primary text.
pub const INK: u32 = 0xFF17_1717;
/// Hover of the primary control.
pub const INK_HOVER: u32 = 0xFF00_0000;
/// Secondary text. 4.8:1 on white.
pub const MUTED: u32 = 0xFF64_748B;
/// Captions use the same value as MUTED; a lighter grey would fail contrast.
pub const FAINT: u32 = 0xFF64_748B;

pub const LINE: u32 = 0xFFE5_E5E5;
pub const BORDER: u32 = 0xFFE5_E5E5;
/// Hover of a bordered, unselected control.
pub const HOVER_LINE: u32 = 0xFF9C_A3AF;
pub const HOVER_FILL: u32 = 0xFFF5_F5F5;

/// The one accent: selection, primary action and progress share it, so no window
/// shows two competing colours.
pub const ACCENT: u32 = 0xFF43_38CA;
pub const ACCENT_HOVER: u32 = 0xFF37_30A3;
/// Tint of a selected card — the only tinted surface in the window.
pub const ACCENT_SOFT: u32 = 0xFFF5_F3FF;
pub const TRACK: u32 = 0xFFF1_F5F9;

pub const DISABLED_FILL: u32 = 0xFFF1_F5F9;
pub const DISABLED_INK: u32 = 0xFF8A_94A6;

pub const GREEN: u32 = 0xFF15_803D;
pub const RED: u32 = 0xFFDC_2626;
pub const DANGER_HOVER: u32 = 0xFFB9_1C1C;
pub const DANGER_LINE: u32 = 0xFFFC_A5A5;

/// Ring of an unselected choice.
pub const RADIO_OFF: u32 = 0xFFCB_D5E1;

#[cfg(test)]
mod tests {
    /// Every colour is an `0xFFRRGGBB` literal. The drawing code must not contain
    /// one: a stray hex value is exactly how the wizard ended up with five blues.
    #[test]
    fn drawing_code_uses_only_tokens() {
        let source = include_str!("ui.rs");
        let bytes: Vec<char> = source.chars().collect();
        let mut found = Vec::new();
        let mut index = 0;
        while index + 1 < bytes.len() {
            if bytes[index] == '0' && bytes[index + 1] == 'x' {
                let mut digits = String::new();
                let mut cursor = index + 2;
                while cursor < bytes.len() && (bytes[cursor].is_ascii_hexdigit() || bytes[cursor] == '_')
                {
                    if bytes[cursor] != '_' {
                        digits.push(bytes[cursor]);
                    }
                    cursor += 1;
                }
                if digits.len() == 8 && digits.to_ascii_uppercase().starts_with("FF") {
                    let line = source[..source
                        .char_indices()
                        .nth(index)
                        .map(|(byte, _)| byte)
                        .unwrap_or(0)]
                        .lines()
                        .count();
                    found.push(format!("line {line}: 0x{digits}"));
                }
            }
            index += 1;
        }
        assert!(
            found.is_empty(),
            "colour literals in ui.rs, use theme::* instead: {found:?}"
        );
    }
}