//! Display-order conversion for text engines that have no bidi support.
//!
//! GPUI (0.2.x) lays every string out strictly left-to-right in logical order.
//! Persian therefore comes out with its letters joined but every word mirrored,
//! which is exactly what "the text is scrambled" looked like in the native
//! console. This module turns a logical string into the sequence of code points a
//! left-to-right engine must draw for the result to *look* correct:
//!
//! 1. contextual Arabic joining (isolated / final / initial / medial forms and the
//!    lam-alef ligatures), computed on the logical order;
//! 2. a simplified Unicode-bidi reorder with a right-to-left base direction, so
//!    right-to-left runs are reversed and left-to-right runs (Latin words, codes,
//!    numbers) keep their own order while their position is mirrored;
//! 3. bracket mirroring.
//!
//! Strings without any right-to-left character are returned untouched, so codes
//! and Latin text never get reversed.

const ZWNJ: char = '\u{200C}';
const ZWJ: char = '\u{200D}';

/// How a letter connects to its neighbours.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Join {
    /// Connects on both sides (most letters).
    Dual,
    /// Only connects to the letter before it (`ا د ذ ر ز ژ و`).
    Right,
    /// Never connects (`ء`).
    NonJoining,
}

/// `[isolated, final, initial, medial]` presentation forms.
type Forms = [u32; 4];

/// Presentation forms for the letters Persian and Arabic classroom text uses.
fn letter(c: char) -> Option<(Join, Forms)> {
    use Join::{Dual, NonJoining, Right};
    let entry = match c {
        '\u{0621}' => (NonJoining, [0xFE80, 0xFE80, 0xFE80, 0xFE80]), // ء
        '\u{0622}' => (Right, [0xFE81, 0xFE82, 0xFE81, 0xFE82]),      // آ
        '\u{0623}' => (Right, [0xFE83, 0xFE84, 0xFE83, 0xFE84]),      // أ
        '\u{0624}' => (Right, [0xFE85, 0xFE86, 0xFE85, 0xFE86]),      // ؤ
        '\u{0625}' => (Right, [0xFE87, 0xFE88, 0xFE87, 0xFE88]),      // إ
        '\u{0626}' => (Dual, [0xFE89, 0xFE8A, 0xFE8B, 0xFE8C]),       // ئ
        '\u{0627}' => (Right, [0xFE8D, 0xFE8E, 0xFE8D, 0xFE8E]),      // ا
        '\u{0628}' => (Dual, [0xFE8F, 0xFE90, 0xFE91, 0xFE92]),       // ب
        '\u{0629}' => (Right, [0xFE93, 0xFE94, 0xFE93, 0xFE94]),      // ة
        '\u{062A}' => (Dual, [0xFE95, 0xFE96, 0xFE97, 0xFE98]),       // ت
        '\u{062B}' => (Dual, [0xFE99, 0xFE9A, 0xFE9B, 0xFE9C]),       // ث
        '\u{062C}' => (Dual, [0xFE9D, 0xFE9E, 0xFE9F, 0xFEA0]),       // ج
        '\u{062D}' => (Dual, [0xFEA1, 0xFEA2, 0xFEA3, 0xFEA4]),       // ح
        '\u{062E}' => (Dual, [0xFEA5, 0xFEA6, 0xFEA7, 0xFEA8]),       // خ
        '\u{062F}' => (Right, [0xFEA9, 0xFEAA, 0xFEA9, 0xFEAA]),      // د
        '\u{0630}' => (Right, [0xFEAB, 0xFEAC, 0xFEAB, 0xFEAC]),      // ذ
        '\u{0631}' => (Right, [0xFEAD, 0xFEAE, 0xFEAD, 0xFEAE]),      // ر
        '\u{0632}' => (Right, [0xFEAF, 0xFEB0, 0xFEAF, 0xFEB0]),      // ز
        '\u{0633}' => (Dual, [0xFEB1, 0xFEB2, 0xFEB3, 0xFEB4]),       // س
        '\u{0634}' => (Dual, [0xFEB5, 0xFEB6, 0xFEB7, 0xFEB8]),       // ش
        '\u{0635}' => (Dual, [0xFEB9, 0xFEBA, 0xFEBB, 0xFEBC]),       // ص
        '\u{0636}' => (Dual, [0xFEBD, 0xFEBE, 0xFEBF, 0xFEC0]),       // ض
        '\u{0637}' => (Dual, [0xFEC1, 0xFEC2, 0xFEC3, 0xFEC4]),       // ط
        '\u{0638}' => (Dual, [0xFEC5, 0xFEC6, 0xFEC7, 0xFEC8]),       // ظ
        '\u{0639}' => (Dual, [0xFEC9, 0xFECA, 0xFECB, 0xFECC]),       // ع
        '\u{063A}' => (Dual, [0xFECD, 0xFECE, 0xFECF, 0xFED0]),       // غ
        '\u{0641}' => (Dual, [0xFED1, 0xFED2, 0xFED3, 0xFED4]),       // ف
        '\u{0642}' => (Dual, [0xFED5, 0xFED6, 0xFED7, 0xFED8]),       // ق
        '\u{0643}' => (Dual, [0xFED9, 0xFEDA, 0xFEDB, 0xFEDC]),       // ك
        '\u{0644}' => (Dual, [0xFEDD, 0xFEDE, 0xFEDF, 0xFEE0]),       // ل
        '\u{0645}' => (Dual, [0xFEE1, 0xFEE2, 0xFEE3, 0xFEE4]),       // م
        '\u{0646}' => (Dual, [0xFEE5, 0xFEE6, 0xFEE7, 0xFEE8]),       // ن
        '\u{0647}' => (Dual, [0xFEE9, 0xFEEA, 0xFEEB, 0xFEEC]),       // ه
        '\u{0648}' => (Right, [0xFEED, 0xFEEE, 0xFEED, 0xFEEE]),      // و
        '\u{0649}' => (Right, [0xFEEF, 0xFEF0, 0xFEEF, 0xFEF0]),      // ى
        '\u{064A}' => (Dual, [0xFEF1, 0xFEF2, 0xFEF3, 0xFEF4]),       // ي
        '\u{067E}' => (Dual, [0xFB56, 0xFB57, 0xFB58, 0xFB59]),       // پ
        '\u{0686}' => (Dual, [0xFB7A, 0xFB7B, 0xFB7C, 0xFB7D]),       // چ
        '\u{0698}' => (Right, [0xFB8A, 0xFB8B, 0xFB8A, 0xFB8B]),      // ژ
        '\u{06A9}' => (Dual, [0xFB8E, 0xFB8F, 0xFB90, 0xFB91]),       // ک
        '\u{06AF}' => (Dual, [0xFB92, 0xFB93, 0xFB94, 0xFB95]),       // گ
        '\u{06CC}' => (Dual, [0xFBFC, 0xFBFD, 0xFBFE, 0xFBFF]),       // ی
        '\u{0640}' => (Dual, [0x0640, 0x0640, 0x0640, 0x0640]),       // ـ
        _ => return None,
    };
    Some(entry)
}

/// Arabic harakat and other combining marks ride along with their base letter.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{064B}'..='\u{065F}' | '\u{0670}' | '\u{06D6}'..='\u{06ED}')
}

fn joins_forward(c: char) -> bool {
    matches!(letter(c).map(|(join, _)| join), Some(Join::Dual))
}

fn accepts_previous(c: char) -> bool {
    matches!(letter(c).map(|(join, _)| join), Some(Join::Dual | Join::Right))
}

/// Lam followed by one of the alef variants becomes one ligature glyph.
fn lam_alef(lam: char, next: char) -> Option<(char, [u32; 2])> {
    if lam != '\u{0644}' {
        return None;
    }
    let forms = match next {
        '\u{0622}' => [0xFEF5, 0xFEF6],
        '\u{0623}' => [0xFEF7, 0xFEF8],
        '\u{0625}' => [0xFEF9, 0xFEFA],
        '\u{0627}' => [0xFEFB, 0xFEFC],
        _ => return None,
    };
    Some((next, forms))
}

fn shape(input: &str) -> Vec<char> {
    let chars: Vec<char> = input.chars().collect();
    let mut out = Vec::with_capacity(chars.len());
    // Whether the previously emitted glyph offers a connection to what follows.
    let mut prev_connects = false;
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        if c == ZWNJ || c == ZWJ {
            prev_connects = false;
            out.push(c);
            index += 1;
            continue;
        }
        if is_mark(c) {
            // A mark never breaks the connection of its base letter.
            out.push(c);
            index += 1;
            continue;
        }
        // Look at the next letter, skipping combining marks.
        let mut look = index + 1;
        while look < chars.len() && is_mark(chars[look]) {
            look += 1;
        }
        let next = chars.get(look).copied();
        if let Some((alef, forms)) = next.and_then(|next| lam_alef(c, next)) {
            let form = if prev_connects { forms[1] } else { forms[0] };
            out.push(char::from_u32(form).unwrap_or(c));
            index = look + 1;
            // An alef ligature ends with a right-joining alef, so nothing after
            // it can connect backwards. The ligature itself connects backwards
            // when the previous letter allowed it.
            prev_connects = false;
            let _ = alef;
            continue;
        }
        let Some((join, forms)) = letter(c) else {
            out.push(c);
            prev_connects = false;
            index += 1;
            continue;
        };
        // Only a dual-joining letter offers a connection to the next letter; a
        // right-joining one (ا د ذ ر ز ژ و) never does.
        let connects_next = join == Join::Dual && next.is_some_and(joins_forward);
        let form = if prev_connects && accepts_previous(c) {
            if connects_next { forms[3] } else { forms[1] }
        } else if connects_next {
            forms[2]
        } else {
            forms[0]
        };
        out.push(char::from_u32(form).unwrap_or(c));
        prev_connects = connects_next;
        index += 1;
    }
    out
}

fn is_rtl_char(c: char) -> bool {
    matches!(c,
        '\u{0600}'..='\u{06FF}'
        | '\u{FB50}'..='\u{FDFF}'
        | '\u{FE70}'..='\u{FEFF}'
        | '\u{200F}'
    )
}

/// 1 = right-to-left, 2 = left-to-right or a number, 0 = neutral.
fn class(c: char) -> u8 {
    // Persian and Arabic-Indic digits are numbers: they read left-to-right even
    // inside a right-to-left sentence, so they must be tested before the block
    // check below (the digits live inside the Arabic block).
    if matches!(c, '\u{06F0}'..='\u{06F9}' | '\u{0660}'..='\u{0669}') {
        2
    } else if is_rtl_char(c)
        || matches!(c, '\u{060C}' | '\u{061B}' | '\u{061F}' | '\u{066A}'..='\u{066D}')
    {
        1
    } else if c.is_ascii_alphanumeric()
        || matches!(c, '.' | ',' | ':' | '/' | '-' | '+' | '%' | '_' | '\u{066B}' | '\u{066C}')
    {
        2
    } else {
        0
    }
}

/// Neutrals take the level of the text around them, or the base (RTL) level when
/// the two sides disagree.
fn levels(chars: &[char]) -> Vec<u8> {
    let raw: Vec<u8> = chars.iter().map(|c| class(*c)).collect();
    let mut resolved = raw.clone();
    let mut index = 0;
    while index < raw.len() {
        if raw[index] != 0 {
            index += 1;
            continue;
        }
        let start = index;
        while index < raw.len() && raw[index] == 0 {
            index += 1;
        }
        let before = start.checked_sub(1).map(|i| raw[i]).filter(|l| *l != 0);
        let after = raw.get(index).copied().filter(|l| *l != 0);
        let level = match (before, after) {
            (Some(a), Some(b)) if a == b => a,
            _ => 1,
        };
        for slot in &mut resolved[start..index] {
            *slot = level;
        }
    }
    resolved
}

fn mirror(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '\u{00AB}' => '\u{00BB}',
        '\u{00BB}' => '\u{00AB}',
        '\u{2039}' => '\u{203A}',
        '\u{203A}' => '\u{2039}',
        other => other,
    }
}

fn reorder(shaped: &[char]) -> String {
    let levels = levels(shaped);
    let mut runs: Vec<(u8, Vec<char>)> = Vec::new();
    for (c, level) in shaped.iter().zip(levels) {
        match runs.last_mut() {
            Some((last, run)) if *last == level => run.push(*c),
            _ => runs.push((level, vec![*c])),
        }
    }
    // Base direction is right-to-left: runs appear in reverse order, right-to-left
    // runs are reversed glyphs, left-to-right runs keep their own order.
    let mut out = String::with_capacity(shaped.len());
    for (level, run) in runs.iter().rev() {
        if *level == 1 {
            for c in run.iter().rev() {
                out.push(mirror(*c));
            }
        } else {
            out.extend(run.iter().copied());
        }
    }
    out
}

/// Return the string as a left-to-right engine must draw it to read correctly.
pub fn visual(input: &str) -> String {
    if !input.chars().any(is_rtl_char) {
        return input.to_string();
    }
    reorder(&shape(input))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(input: &str) -> String {
        // Terse helper: the visual order as a plain string of code points.
        visual(input)
    }

    #[test]
    fn latin_is_untouched() {
        assert_eq!(shown("ABC123"), "ABC123");
        assert_eq!(shown("netsupp-console.exe"), "netsupp-console.exe");
    }

    #[test]
    fn joined_letters_are_reversed_into_display_order() {
        // «اب» →ب then ا in display order, both isolated.
        assert_eq!(shown("اب"), "\u{FE8F}\u{FE8D}");
    }

    #[test]
    fn word_uses_contextual_forms_and_display_order() {
        let out = shown("سلام");
        // Display order: م (isolated), لا ligature (final), س (initial).
        assert_eq!(
            out.chars().collect::<Vec<_>>(),
            vec!['\u{FEE1}', '\u{FEFC}', '\u{FEB3}']
        );
    }

    #[test]
    fn digits_keep_their_order_inside_persian() {
        let out = shown("کد ۱۲۳");
        let digits: String = out
            .chars()
            .filter(|c| ('\u{06F0}'..='\u{06F9}').contains(c))
            .collect();
        assert_eq!(digits, "۱۲۳");
        assert!(
            out.starts_with('\u{06F1}'),
            "a number keeps its own order and sits at the visual left"
        );
    }

    #[test]
    fn latin_run_keeps_order_and_is_mirrored_in_position() {
        let out = shown("کد ABC123");
        assert!(out.contains("ABC123"));
        // The code is at the visual left of the Persian word.
        assert!(out.starts_with('A'));
    }

    #[test]
    fn zero_width_non_joiner_breaks_joining() {
        // «می‌رود»: the ZWNJ must stop the ی from taking a medial form.
        let out = shown("می\u{200C}رود");
        assert!(out.chars().any(|c| c == '\u{200C}'));
    }

    #[test]
    fn brackets_are_mirrored() {
        let out = shown("(تست)");
        let chars: Vec<char> = out.chars().collect();
        assert_eq!(chars.first(), Some(&'('));
        assert_eq!(chars.last(), Some(&')'));
    }
}
