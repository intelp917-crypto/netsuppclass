//! The class code: six characters a teacher reads aloud once.
//!
//! The alphabet leaves out `I`, `L`, `O`, `0` and `1` because they are read
//! wrong on a projector, and every letter is written uppercase.

/// Six characters, each one from this alphabet.
pub const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
pub const LENGTH: usize = 6;

pub fn new_code() -> anyhow::Result<String> {
    let mut raw = [0u8; LENGTH];
    getrandom::getrandom(&mut raw)
        .map_err(|err| anyhow::anyhow!("the system random generator failed: {err}"))?;
    Ok(raw
        .iter()
        .map(|byte| ALPHABET[*byte as usize % ALPHABET.len()] as char)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn a_code_has_six_characters_from_the_alphabet() {
        for _ in 0..20 {
            let code = new_code().expect("the system random generator");
            assert_eq!(code.chars().count(), LENGTH);
            for letter in code.bytes() {
                assert!(ALPHABET.contains(&letter), "{letter} is in the alphabet");
            }
            assert_eq!(code, code.to_uppercase());
        }
    }

    #[test]
    fn two_codes_are_not_the_same() {
        let mut seen = HashSet::new();
        for _ in 0..20 {
            seen.insert(new_code().expect("the system random generator"));
        }
        assert!(seen.len() > 1);
    }
}
