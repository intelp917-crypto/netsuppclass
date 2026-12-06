//! Put one help request into a student's data folder, the way the tray icon
//! will in M4.
//!
//! The queue itself is the product: this example only calls it so a script can
//! measure the wait while the teacher is away, without clicking a tray icon.
//!
//!   cargo run -p netsupp-classroom --example ask -- <data-dir> <text>

fn main() -> anyhow::Result<()> {
    let mut arguments = std::env::args().skip(1);
    let data_dir = arguments
        .next()
        .ok_or_else(|| anyhow::anyhow!("usage: ask <data-dir> <text>"))?;
    let text = arguments
        .next()
        .ok_or_else(|| anyhow::anyhow!("usage: ask <data-dir> <text>"))?;
    netsupp_classroom::asks::enqueue(std::path::Path::new(&data_dir), &text)?;
    println!("queued: {text}");
    Ok(())
}
