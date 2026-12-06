//! Render the overlay window into a BMP for the measurement in `tools/`.
//!
//! `PrintWindow` is used instead of a desktop screenshot: the file contains
//! the overlay's own drawing and never the desktop behind it.

use std::ffi::c_void;
use std::path::Path;

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
};
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, PW_RENDERFULLCONTENT};

pub(super) fn capture(hwnd: HWND, path: &Path) -> anyhow::Result<(i32, i32)> {
    unsafe {
        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            anyhow::bail!("the overlay window has no rectangle");
        }
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 {
            anyhow::bail!("the overlay window has an empty rectangle");
        }
        let screen = GetDC(0);
        if screen == 0 {
            anyhow::bail!("the screen could not be read");
        }
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        if memory == 0 || bitmap == 0 {
            if bitmap != 0 {
                DeleteObject(bitmap as _);
            }
            if memory != 0 {
                DeleteDC(memory);
            }
            ReleaseDC(0, screen);
            anyhow::bail!("the capture surface could not be made");
        }
        let old = SelectObject(memory, bitmap as _);
        let drawn = PrintWindow(hwnd, memory, PW_RENDERFULLCONTENT);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
        let lines = if drawn == 0 {
            0
        } else {
            GetDIBits(
                memory,
                bitmap,
                0,
                height as u32,
                pixels.as_mut_ptr() as *mut c_void,
                &mut info,
                DIB_RGB_COLORS,
            )
        };
        SelectObject(memory, old);
        DeleteObject(bitmap as _);
        DeleteDC(memory);
        ReleaseDC(0, screen);
        if drawn == 0 || lines == 0 {
            anyhow::bail!("the window could not be rendered");
        }
        let file = std::fs::File::create(path)
            .map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))?;
        let mut writer = std::io::BufWriter::new(file);
        write_bmp(&mut writer, width, height, &pixels)?;
        Ok((width, height))
    }
}

fn write_bmp(
    writer: &mut impl std::io::Write,
    width: i32,
    height: i32,
    pixels: &[u8],
) -> anyhow::Result<()> {
    let size = 54u32 + (pixels.len() as u32);
    writer.write_all(b"BM")?;
    writer.write_all(&size.to_le_bytes())?;
    writer.write_all(&[0, 0, 0, 0])?;
    writer.write_all(&54u32.to_le_bytes())?;
    writer.write_all(&40u32.to_le_bytes())?;
    writer.write_all(&width.to_le_bytes())?;
    writer.write_all(&height.to_le_bytes())?;
    writer.write_all(&1u16.to_le_bytes())?;
    writer.write_all(&32u16.to_le_bytes())?;
    writer.write_all(&0u32.to_le_bytes())?;
    writer.write_all(&(pixels.len() as u32).to_le_bytes())?;
    writer.write_all(&[0u8; 16])?;
    writer.write_all(pixels)?;
    writer.flush()?;
    Ok(())
}
