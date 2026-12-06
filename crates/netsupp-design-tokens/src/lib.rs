//! The one source of colours, type, spacing, radii and motion.
//!
//! The token file is `resources/design-tokens.json`. The interface uses the
//! CSS this crate generates from it (`netsupp-tokens` writes the file), and a
//! test fails when the checked-in CSS differs from the generated one, so a
//! hand edit cannot make the two drift apart. The contrast test fails when a
//! text colour is under 4.5:1 against the surface it is drawn on, in either
//! theme.

use serde::Deserialize;
use thiserror::Error;

pub const TOKENS_FILE: &str = "resources/design-tokens.json";
pub const GENERATED_FILE: &str = "apps/netsupp-ui/web/tokens.css";

#[derive(Debug, Clone, Deserialize)]
pub struct Tokens {
    pub version: u32,
    pub color: Colors,
    pub font: Font,
    pub space: Space,
    pub radius: Radius,
    pub size: Size,
    pub motion: Motion,
}

/// One colour per theme: `[light, dark]`.
#[derive(Debug, Clone, Deserialize)]
pub struct Colors {
    pub bg: [String; 2],
    pub surface: [String; 2],
    pub ink: [String; 2],
    pub muted: [String; 2],
    pub line: [String; 2],
    pub accent: [String; 2],
    pub on_accent: [String; 2],
    pub success: [String; 2],
    pub danger: [String; 2],
    pub field: [String; 2],
    /// The one warm accent: the premium mark, never a second brand colour.
    pub highlight: [String; 2],
}

#[derive(Debug, Clone, Deserialize)]
pub struct Font {
    pub family: String,
    pub caption: f32,
    pub body: f32,
    pub title: f32,
    pub window: f32,
    pub display: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Space {
    pub xs: f32,
    pub s: f32,
    pub m: f32,
    pub l: f32,
    pub xl: f32,
    pub xxl: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Radius {
    pub s: f32,
    pub m: f32,
    pub pill: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Size {
    pub control: f32,
    pub touch: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Motion {
    pub fast: u32,
    pub normal: u32,
}

#[derive(Debug, Error)]
pub enum TokenError {
    #[error("the token file could not be read: {0}")]
    Io(#[from] std::io::Error),
    #[error("the token file is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("token version {0} is not supported (this build reads version 1)")]
    Version(u32),
    #[error("{0} is not a hex colour")]
    Color(String),
}

impl Tokens {
    pub fn from_json(text: &str) -> Result<Self, TokenError> {
        // The version is read first, so a file from a newer build says so
        // instead of failing with a misleading "missing field" error.
        #[derive(Deserialize)]
        struct VersionOnly {
            version: u32,
        }
        let version: VersionOnly = serde_json::from_str(text)?;
        if version.version != 1 {
            return Err(TokenError::Version(version.version));
        }
        let tokens: Tokens = serde_json::from_str(text)?;
        tokens.check_colors()?;
        Ok(tokens)
    }

    pub fn load(path: &std::path::Path) -> Result<Self, TokenError> {
        Self::from_json(&std::fs::read_to_string(path)?)
    }

    fn check_colors(&self) -> Result<(), TokenError> {
        for value in self
            .color
            .all()
            .into_iter()
            .chain(std::iter::once(self.font.family.as_str()))
        {
            let _ = value;
        }
        for color in self.color.all() {
            if !is_hex(color) {
                return Err(TokenError::Color(color.to_string()));
            }
        }
        Ok(())
    }

    /// The CSS the interface links: one block for light and one inside
    /// `prefers-color-scheme: dark`, so the whole interface follows the
    /// system setting without a second design.
    pub fn to_css(&self) -> String {
        let light = self.variables(0);
        let dark = self.variables(1);
        let mut css = String::new();
        css.push_str("/* Generated from resources/design-tokens.json — do not edit by hand. */\n");
        css.push_str(":root {\n");
        css.push_str(&light);
        css.push_str("}\n\n@media (prefers-color-scheme: dark) {\n");
        css.push_str("  :root {\n");
        css.push_str(&dark);
        css.push_str("  }\n}\n");
        css
    }

    fn variables(&self, theme: usize) -> String {
        let color = &self.color;
        let font = &self.font;
        let mut out = String::new();
        let mut line = |name: &str, value: String| {
            out.push_str(&format!("  --{name}: {value};\n"));
        };
        line("bg", color.bg[theme].clone());
        line("surface", color.surface[theme].clone());
        line("ink", color.ink[theme].clone());
        line("muted", color.muted[theme].clone());
        line("line", color.line[theme].clone());
        line("accent", color.accent[theme].clone());
        line("on-accent", color.on_accent[theme].clone());
        line("success", color.success[theme].clone());
        line("danger", color.danger[theme].clone());
        line("field", color.field[theme].clone());
        line("highlight", color.highlight[theme].clone());
        line(
            "font-family",
            format!("\"{}\", \"Segoe UI\", Tahoma, sans-serif", font.family),
        );
        line("font-caption", format!("{}px", font.caption));
        line("font-body", format!("{}px", font.body));
        line("font-title", format!("{}px", font.title));
        line("font-window", format!("{}px", font.window));
        line("font-display", format!("{}px", font.display));
        line("space-xs", format!("{}px", self.space.xs));
        line("space-s", format!("{}px", self.space.s));
        line("space-m", format!("{}px", self.space.m));
        line("space-l", format!("{}px", self.space.l));
        line("space-xl", format!("{}px", self.space.xl));
        line("space-xxl", format!("{}px", self.space.xxl));
        line("radius-s", format!("{}px", self.radius.s));
        line("radius-m", format!("{}px", self.radius.m));
        line("radius-pill", format!("{}px", self.radius.pill));
        line("size-control", format!("{}px", self.size.control));
        line("size-touch", format!("{}px", self.size.touch));
        line("motion-fast", format!("{}ms", self.motion.fast));
        line("motion-normal", format!("{}ms", self.motion.normal));
        out
    }

    /// The WCAG contrast ratio of two hex colours, from 1.0 to 21.0.
    pub fn contrast(first: &str, second: &str) -> Result<f32, TokenError> {
        let first = luminance(first)?;
        let second = luminance(second)?;
        let (lighter, darker) = if first > second {
            (first, second)
        } else {
            (second, first)
        };
        Ok((lighter + 0.05) / (darker + 0.05))
    }
}

impl Colors {
    /// Every colour of the file, light and dark, in one list.
    pub fn all(&self) -> Vec<&str> {
        let mut out = Vec::new();
        macro_rules! push {
            ($($field:ident),*) => { $( out.push(self.$field[0].as_str()); out.push(self.$field[1].as_str()); )* };
        }
        push!(
            bg, surface, ink, muted, line, accent, on_accent, success, danger, field, highlight
        );
        out
    }
}

fn is_hex(color: &str) -> bool {
    let bytes = color.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(|byte| byte.is_ascii_hexdigit())
}

fn luminance(color: &str) -> Result<f32, TokenError> {
    if !is_hex(color) {
        return Err(TokenError::Color(color.to_string()));
    }
    let byte = |at: usize| u8::from_str_radix(&color[at..at + 2], 16).unwrap_or(0) as f32 / 255.0;
    let linear = |value: f32| {
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    Ok(0.2126 * linear(byte(1)) + 0.7152 * linear(byte(3)) + 0.0722 * linear(byte(5)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens() -> Tokens {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(TOKENS_FILE);
        Tokens::load(&path).expect("the token file is in the repository")
    }

    #[test]
    fn the_token_file_is_valid() {
        let tokens = tokens();
        assert_eq!(tokens.version, 1);
        assert_eq!(tokens.font.family, "Vazirmatn");
        assert!(tokens.size.touch >= 44.0, "a touch target is at least 44px");
        assert!(tokens.font.caption >= 12.5, "nothing is below 12.5px");
    }

    #[test]
    fn every_text_colour_reads_on_both_surfaces() {
        let tokens = tokens();
        for theme in 0..2 {
            for background in [&tokens.color.bg[theme], &tokens.color.surface[theme]] {
                for text in [
                    &tokens.color.ink[theme],
                    &tokens.color.muted[theme],
                    &tokens.color.accent[theme],
                    &tokens.color.danger[theme],
                ] {
                    let ratio = Tokens::contrast(text, background).expect("a hex colour");
                    assert!(
                        ratio >= 4.5,
                        "theme {theme}: {text} on {background} is {ratio:.2}:1, under 4.5:1"
                    );
                }
            }
        }
    }

    #[test]
    fn the_checked_in_css_is_the_generated_css() {
        let tokens = tokens();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(GENERATED_FILE);
        let checked_in = std::fs::read_to_string(&path).expect("the generated CSS is checked in");
        assert_eq!(
            checked_in,
            tokens.to_css(),
            "{GENERATED_FILE} drifted from the token file; run `cargo run -p netsupp-design-tokens --bin netsupp-tokens -- {GENERATED_FILE}`"
        );
    }

    #[test]
    fn a_bad_colour_is_refused() {
        let mut text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(TOKENS_FILE),
        )
        .expect("the token file");
        text = text.replace(
            "\"surface\": [\"#FFFFFF\", \"#111A17\"]",
            "\"surface\": [\"#FFFFFF\", \"#111A1\"]",
        );
        assert!(matches!(
            Tokens::from_json(&text),
            Err(TokenError::Color(_))
        ));
    }

    #[test]
    fn a_newer_version_is_refused() {
        assert!(matches!(
            Tokens::from_json("{\"version\": 2}"),
            Err(TokenError::Version(2))
        ));
    }
}
