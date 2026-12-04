//! Draw the student's lock or message window and capture it into a BMP.
//!
//! The screenshot is of the real drawing code: `PrintWindow` renders this
//! window, never the desktop behind it, so the picture holds no private
//! content of the machine that runs it.
//!
//!   cargo run -p netsupp-win --example overlay-shot -- <out.bmp> <lock|message> <text>

fn main() -> anyhow::Result<()> {
    let mut arguments = std::env::args().skip(1);
    let out = arguments
        .next()
        .ok_or_else(|| anyhow::anyhow!("usage: overlay-shot <out.bmp> <lock|message> <text>"))?;
    let mode = arguments
        .next()
        .ok_or_else(|| anyhow::anyhow!("usage: overlay-shot <out.bmp> <lock|message> <text>"))?;
    let text = arguments
        .next()
        .ok_or_else(|| anyhow::anyhow!("usage: overlay-shot <out.bmp> <lock|message> <text>"))?;
    match mode.as_str() {
        "lock" => netsupp_win::overlay::show_lock(&text)?,
        "message" => netsupp_win::overlay::show_message(&text)?,
        other => anyhow::bail!("unknown mode {other}: lock or message"),
    }
    std::thread::sleep(std::time::Duration::from_millis(400));
    let (width, height) = netsupp_win::overlay::capture_bmp(std::path::Path::new(&out))?;
    netsupp_win::overlay::hide();
    std::thread::sleep(std::time::Duration::from_millis(250));
    println!("overlay {width}x{height} -> {out}");
    Ok(())
}
