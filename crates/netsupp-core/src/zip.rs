//! A small ZIP writer and reader (store method) for assignment collection.
//!
//! A classroom assignment folder holds a handful of documents, and the bundle is
//! small enough that compression is not worth a compressor dependency. Entries are
//! written with the "store" method, UTC-free fixed timestamps and UTF-8 names
//! (general-purpose flag bit 11), so Persian file names survive a round trip.
//!
//! The reader is deliberately strict and only understands what this writer
//! produces: no data descriptors, no compression, no encryption. It exists so the
//! writer can be verified in a unit test and so a received bundle can be checked
//! before it is handed to Explorer.

use crate::files::crc32;

const LOCAL_HEADER: u32 = 0x0403_4B50;
const CENTRAL_HEADER: u32 = 0x0201_4B50;
const END_RECORD: u32 = 0x0605_4B50;
/// 1980-01-01, the earliest date the format allows.
const DOS_DATE: u16 = 0x0021;
/// Names are UTF-8; without the flag Windows unpacks mojibake for Persian names.
const FLAG_UTF8: u16 = 0x0800;

fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    let slice = bytes.get(at..at + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let slice = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Build one ZIP archive containing `entries` (name, bytes) in the given order.
///
/// Names use `/` as the separator and are stored as given; the caller is
/// responsible for uniqueness and for keeping them inside the archive root.
pub fn zip_store(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let crc = crc32(data);
        let offset = out.len() as u32;
        let name = name.as_bytes();

        put_u32(&mut out, LOCAL_HEADER);
        put_u16(&mut out, 20); // version needed to extract
        put_u16(&mut out, FLAG_UTF8);
        put_u16(&mut out, 0); // method: store
        put_u16(&mut out, 0); // time
        put_u16(&mut out, DOS_DATE);
        put_u32(&mut out, crc);
        put_u32(&mut out, data.len() as u32);
        put_u32(&mut out, data.len() as u32);
        put_u16(&mut out, name.len() as u16);
        put_u16(&mut out, 0); // extra field length
        out.extend_from_slice(name);
        out.extend_from_slice(data);

        put_u32(&mut central, CENTRAL_HEADER);
        put_u16(&mut central, 20); // version made by
        put_u16(&mut central, 20); // version needed to extract
        put_u16(&mut central, FLAG_UTF8);
        put_u16(&mut central, 0);
        put_u16(&mut central, 0);
        put_u16(&mut central, DOS_DATE);
        put_u32(&mut central, crc);
        put_u32(&mut central, data.len() as u32);
        put_u32(&mut central, data.len() as u32);
        put_u16(&mut central, name.len() as u16);
        put_u16(&mut central, 0); // extra
        put_u16(&mut central, 0); // comment
        put_u16(&mut central, 0); // disk number
        put_u16(&mut central, 0); // internal attributes
        put_u32(&mut central, 0); // external attributes
        put_u32(&mut central, offset);
        central.extend_from_slice(name);
    }

    let central_offset = out.len() as u32;
    out.extend_from_slice(&central);
    put_u32(&mut out, END_RECORD);
    put_u16(&mut out, 0); // disk
    put_u16(&mut out, 0); // disk with the central directory
    put_u16(&mut out, entries.len() as u16);
    put_u16(&mut out, entries.len() as u16);
    put_u32(&mut out, central.len() as u32);
    put_u32(&mut out, central_offset);
    put_u16(&mut out, 0); // archive comment
    out
}

/// Read back an archive written by [`zip_store`], checking every CRC.
///
/// Anything else (compression, data descriptors, a truncated tail) is refused
/// rather than guessed at, so a damaged bundle never looks like a valid one.
pub fn read_store(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let end = bytes
        .len()
        .checked_sub(22)
        .and_then(|at| bytes.len().checked_sub(at))
        .map(|_| &bytes[bytes.len() - 22..])
        .ok_or_else(|| "بستهٔ ZIP ناقص است".to_string())?;
    if read_u32(end, 0) != Some(END_RECORD) {
        return Err("پایان بستهٔ ZIP پیدا نشد".into());
    }
    let count = read_u16(end, 10).ok_or("شمارِ فایل‌های ZIP خوانده نشد")? as usize;
    let central_size = read_u32(end, 12).ok_or("اندازهٔ فهرست ZIP خوانده نشد")? as usize;
    let central_offset = read_u32(end, 16).ok_or("جای فهرست ZIP خوانده نشد")? as usize;
    let central = bytes
        .get(central_offset..central_offset + central_size)
        .ok_or("فهرست ZIP بیرون از بسته است")?;

    let mut entries = Vec::with_capacity(count);
    let mut at = 0usize;
    while at + 46 <= central.len() {
        if read_u32(central, at) != Some(CENTRAL_HEADER) {
            return Err("ردیف فهرست ZIP معتبر نیست".into());
        }
        if read_u16(central, at + 10).unwrap_or(1) != 0 {
            return Err("ZIP فشرده پشتیبانی نمی‌شود".into());
        }
        let crc = read_u32(central, at + 16).ok_or("CRC ردیف ZIP خوانده نشد")?;
        let size = read_u32(central, at + 24).ok_or("اندازهٔ ردیف ZIP خوانده نشد")? as usize;
        let name_len = read_u16(central, at + 28).ok_or("نام ردیف ZIP خوانده نشد")? as usize;
        let extra_len = read_u16(central, at + 30).unwrap_or(0) as usize;
        let comment_len = read_u16(central, at + 32).unwrap_or(0) as usize;
        let local = read_u32(central, at + 42).ok_or("جای دادهٔ ZIP خوانده نشد")? as usize;
        let name = String::from_utf8(
            central
                .get(at + 46..at + 46 + name_len)
                .ok_or("نام فایل ZIP ناقص است")?
                .to_vec(),
        )
        .map_err(|_| "نام فایل ZIP معتبر نیست".to_string())?;

        let local_name_len = read_u16(bytes, local + 26).ok_or("سرصفحهٔ ZIP خوانده نشد")? as usize;
        let local_extra_len =
            read_u16(bytes, local + 28).ok_or("سرصفحهٔ ZIP خوانده نشد")? as usize;
        let start = local + 30 + local_name_len + local_extra_len;
        let data = bytes
            .get(start..start + size)
            .ok_or("دادهٔ فایل ZIP ناقص است")?
            .to_vec();
        if crc32(&data) != crc {
            return Err(format!("CRC فایل«{name}» نمی‌خواند"));
        }
        entries.push((name, data));
        at += 46 + name_len + extra_len + comment_len;
    }
    if entries.len() != count {
        return Err("شمار فایل‌های ZIP با فهرست نمی‌خواند".into());
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_names_and_bytes() {
        let entries = vec![
            ("تکلیف/درس اول.docx".to_string(), b"first lesson".to_vec()),
            ("تکلیف/answers.txt".to_string(), b"answer key".to_vec()),
            ("empty.txt".to_string(), Vec::new()),
        ];
        let zip = zip_store(&entries);
        let read = read_store(&zip).expect("readable archive");
        assert_eq!(read, entries);
    }

    /// The archive is read by an independent ZIP implementation, so the
    /// header layout (not just our own reader agreeing with our own writer) is
    /// what a real unpacker will see. Persian names are part of the check.
    #[test]
    fn a_standard_zip_reader_reads_the_archive() {
        let zip = zip_store(&[("پوشه/جواب.txt".to_string(), b"hello".to_vec())]);
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).expect("zip reader");
        assert_eq!(archive.len(), 1);
        let mut file = archive.by_index(0).expect("entry");
        let name = file.name().expect("entry name").to_string();
        assert_eq!(name, "پوشه/جواب.txt");
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut data).unwrap();
        assert_eq!(data, b"hello");
    }

    #[test]
    fn a_corrupt_byte_is_refused() {
        let mut zip = zip_store(&[("a.txt".to_string(), b"hello world".to_vec())]);
        let at = zip.windows(5).position(|w| w == b"hello").unwrap();
        zip[at] = b'x';
        assert!(read_store(&zip).is_err());
    }

    #[test]
    fn a_truncated_archive_is_refused() {
        let zip = zip_store(&[("a.txt".to_string(), b"hello".to_vec())]);
        assert!(read_store(&zip[..zip.len() - 1]).is_err());
    }
}
