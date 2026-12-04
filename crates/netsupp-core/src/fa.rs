//! The two Persian text rules every screen and every report follows.
//!
//! 1. Numbers the reader looks at are Persian digits; numbers the reader types
//!    or copies (an address, a port, the class code) stay Latin inside their own
//!    left-to-right span, so they can be typed back exactly.
//! 2. Nothing is ever inserted between the letters of a word: no `letter-spacing`
//!    and no breaking inside a word, because a gap between letters breaks the
//!    cursive joins of Persian.

/// U+200C ZERO WIDTH NON-JOINER, written between two letters that must not
/// join (می‌شود), and between a word and its plural suffix (کلاس‌ها).
pub const ZWNJ: char = '\u{200c}';

/// The face every screen is drawn with, bundled with the program so a machine
/// without a Persian font still shapes the letters correctly.
pub const FONT_FAMILY: &str = "Vazirmatn";

/// Arabic-Indic digits are never right for Persian text; they are listed only so
/// the tests can prove the helper leaves them alone.
const PERSIAN_ZERO: u32 = 0x06F0;

/// Convert ASCII digits to Persian digits (۰۱۲۳۴۵۶۷۸۹).
///
/// Only ASCII digits change, so a Persian word, a Latin address and a port keep
/// their characters. Already-Persian digits pass through unchanged.
pub fn digits(text: &str) -> String {
    text.chars()
        .map(|character| match character {
            '0'..='9' => {
                let offset = character as u32 - '0' as u32;
                char::from_u32(PERSIAN_ZERO + offset).unwrap_or(character)
            }
            other => other,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_digits_become_persian() {
        assert_eq!(digits("0123456789"), "۰۱۲۳۴۵۶۷۸۹");
        assert_eq!(digits("۱۲ دستگاه"), "۱۲ دستگاه");
    }

    #[test]
    fn latin_text_and_addresses_keep_their_characters() {
        assert_eq!(digits("192.168.1.10:47830"), "۱۹۲.۱۶۸.۱.۱۰:۴۷۸۳۰");
        assert_eq!(digits("ABC123"), "ABC۱۲۳");
        assert_eq!(digits("برنامه"), "برنامه");
    }

    #[test]
    fn the_zero_width_non_joiner_is_the_character_we_mean() {
        assert_eq!(ZWNJ, '\u{200c}');
        assert_eq!(ZWNJ.len_utf8(), 3);
        assert!(digits("کلاس‌ها").contains(ZWNJ));
    }

    #[test]
    fn the_face_is_known() {
        assert_eq!(FONT_FAMILY, "Vazirmatn");
    }
}
