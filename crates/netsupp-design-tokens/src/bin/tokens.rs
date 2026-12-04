//! Write the interface's CSS from the token file.
//!
//! ```text
//! cargo run -p netsupp-design-tokens --bin netsupp-tokens -- apps/netsupp-ui/web/tokens.css
//! ```

use std::path::PathBuf;

use netsupp_design_tokens::{GENERATED_FILE, TOKENS_FILE, Tokens};

fn main() -> anyhow::Result<()> {
    let output = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(GENERATED_FILE));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tokens = Tokens::load(&root.join(TOKENS_FILE))?;
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&output, tokens.to_css())?;
    println!("wrote {} from {}", output.display(), TOKENS_FILE);
    Ok(())
}
