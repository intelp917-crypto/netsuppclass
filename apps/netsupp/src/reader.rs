//! The student's dedicated PDF reader.
//!
//! A teacher who shares a PDF decides whether the class follows their page
//! ("قفل اسکرول") or scrolls the file freely. The console cannot reach inside
//! Edge's PDF viewer, so the reader is a small page this computer serves on
//! loopback: the teacher sends a page number and lock flag, the page follows
//! it, and the file itself never leaves `received/`.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

const READER: &str = include_str!("../web/reader.html");

struct Share {
    page: u32,
    locked: bool,
    stopped: bool,
    file: Option<PathBuf>,
}

static SHARE: Mutex<Share> = Mutex::new(Share {
    page: 1,
    locked: true,
    stopped: false,
    file: None,
});

static PORT: OnceLock<u16> = OnceLock::new();
static OPENED: Mutex<bool> = Mutex::new(false);
static CONNECTIONS: AtomicUsize = AtomicUsize::new(0);
const MAX_CONNECTIONS: usize = 16;
const MAX_REQUEST_LINE: u64 = 8 * 1024;

/// `page=3;lock=1;file=درس.pdf` — the small text a `pdf` command carries.
fn parse(text: &str) -> Option<(String, u32, bool)> {
    // `file=` is last and may itself contain `;`; a legal Windows file name
    // can, and splitting every semicolon used to keep only the first part.
    let (head, file) = text.split_once("file=")?;
    let mut page = None;
    let mut locked = None;
    for part in head.split(';') {
        if let Some(value) = part.strip_prefix("page=") {
            page = value.trim().parse::<u32>().ok();
        } else if let Some(value) = part.strip_prefix("lock=") {
            locked = Some(value.trim() == "1");
        }
    }
    let name = netsupp_classroom::files::safe_name(file.trim())?;
    if name.is_empty() {
        return None;
    }
    Some((name, page.unwrap_or(1).max(1), locked.unwrap_or(true)))
}

/// Take one `pdf` command from the teacher and make the reader show it.
/// Returns the same pair every command answers with, for the console's log.
pub fn apply(text: &str, received: &Path) -> (bool, String) {
    if text.trim() == "stop=1" {
        if let Ok(mut current) = SHARE.lock() {
            current.file = None;
            current.stopped = true;
        }
        return (true, "stopped".to_string());
    }
    let Some((name, page, locked)) = parse(text) else {
        return (
            false,
            "a pdf share needs page, lock and a plain file name".to_string(),
        );
    };
    // The page waits for the bytes if the transfer is still running: a reader
    // that refuses a page until the file arrives would lose it for good.
    let path = received.join(&name);
    let Ok(mut current) = SHARE.lock() else {
        return (false, "the reader state is damaged".to_string());
    };
    current.file = Some(path);
    current.page = page;
    current.locked = locked;
    current.stopped = false;
    drop(current);
    // The data folder next to `received/` gets the loopback port, so a test
    // (and the log) can reach the same page the student is reading.
    let data_dir = received.parent().unwrap_or(received);
    if let Some(port) = start(data_dir) {
        open_once(port);
    }
    (true, format!("page={} locked={}", page, locked as u8))
}

/// One loopback page for this run of the program.
fn start(data_dir: &Path) -> Option<u16> {
    if let Some(port) = PORT.get() {
        return Some(*port);
    }
    let listener = TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    let _ = PORT.set(port);
    let _ = std::fs::write(data_dir.join("reader.port"), port.to_string());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if CONNECTIONS.fetch_add(1, Ordering::AcqRel) >= MAX_CONNECTIONS {
                CONNECTIONS.fetch_sub(1, Ordering::AcqRel);
                continue;
            }
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(10)));
                let _ = serve(stream);
                CONNECTIONS.fetch_sub(1, Ordering::AcqRel);
            });
        }
    });
    Some(port)
}

fn serve(mut stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request = String::new();
    // A client that never sends a newline must not grow this string without
    // bound; the loopback page needs only a few dozen bytes.
    reader
        .by_ref()
        .take(MAX_REQUEST_LINE)
        .read_line(&mut request)?;
    if !request.ends_with('\n') {
        return Ok(());
    }
    // The headers must be read before the answer is written, or the client can
    // see the response before it finished sending the request.
    loop {
        let mut line = String::new();
        if reader
            .by_ref()
            .take(MAX_REQUEST_LINE)
            .read_line(&mut line)?
            == 0
            || line == "\r\n"
            || line == "\n"
        {
            break;
        }
    }
    let target = request
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/");
    match target {
        "/" | "/index.html" => respond(&mut stream, "text/html; charset=utf-8", READER.as_bytes()),
        "/state.json" => {
            let body = state_json();
            respond(
                &mut stream,
                "application/json; charset=utf-8",
                body.as_bytes(),
            )
        }
        "/pdf" => match current_pdf() {
            Some(bytes) => respond(&mut stream, "application/pdf", &bytes),
            None => respond(&mut stream, "text/plain; charset=utf-8", b"no pdf"),
        },
        _ => respond(
            &mut stream,
            "text/plain; charset=utf-8",
            "not here".as_bytes(),
        ),
    }
}

fn respond(stream: &mut TcpStream, kind: &str, body: &[u8]) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn current_pdf() -> Option<Vec<u8>> {
    let path = SHARE.lock().ok()?.file.clone()?;
    std::fs::read(path).ok()
}

fn state_json() -> String {
    let (page, locked, stopped, ready, name) = match SHARE.lock() {
        Ok(share) => (
            share.page,
            share.locked,
            share.stopped,
            share
                .file
                .as_ref()
                .map(|path| path.is_file())
                .unwrap_or(false),
            share
                .file
                .as_ref()
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default(),
        ),
        Err(_) => (1, true, false, false, String::new()),
    };
    format!(
        "{{\"page\":{page},\"locked\":{},\"stopped\":{},\"ready\":{},\"name\":\"{}\"}}",
        locked as u8,
        stopped as u8,
        ready as u8,
        name.replace('\\', "\\\\").replace('"', "\\\"")
    )
}

/// Open the reader once; after that the page follows the teacher by itself.
fn open_once(port: u16) {
    // A script that runs the agent keeps the desktop it is testing on quiet,
    // and a test never opens a window of its own.
    if cfg!(test) || std::env::var_os("NETSUPP_NO_BROWSER").is_some() {
        return;
    }
    let Ok(mut opened) = OPENED.lock() else {
        return;
    };
    if *opened {
        return;
    }
    *opened = true;
    drop(opened);
    open_in_browser(port);
}

fn open_in_browser(port: u16) {
    netsupp_win::shell::open_url(&format!("http://127.0.0.1:{port}/"));
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn a_share_carries_page_lock_and_name() {
        let (name, page, locked) = parse("page=4;lock=0;file=درس.pdf").expect("parsed");
        assert_eq!(name, "درس.pdf");
        assert_eq!(page, 4);
        assert!(!locked);
    }

    #[test]
    fn a_path_cannot_escape_received() {
        let (name, _, _) = parse("page=1;lock=1;file=../خارج.pdf").expect("parsed");
        assert_eq!(name, "خارج.pdf");
    }

    #[test]
    fn a_share_without_a_file_is_refused() {
        assert!(parse("page=1;lock=1").is_none());
        assert!(parse("").is_none());
    }

    #[test]
    fn a_page_below_one_starts_at_one() {
        let (_, page, _) = parse("page=0;lock=1;file=a.pdf").expect("parsed");
        assert_eq!(page, 1);
    }

    #[test]
    fn a_file_name_may_contain_a_semicolon() {
        let (name, _, _) = parse("page=2;lock=1;file=تمرین; ۳.pdf").expect("parsed");
        assert_eq!(name, "تمرین; ۳.pdf");
    }

    #[test]
    fn a_share_serves_the_file_and_its_page() {
        use std::io::{Read, Write};
        use std::net::TcpStream;

        let dir = std::env::temp_dir().join(format!("netsupp-reader-{}", std::process::id()));
        let received = dir.join("received");
        std::fs::create_dir_all(&received).expect("a temp folder");
        std::fs::write(received.join("a.pdf"), b"%PDF-1.4\n%%EOF\n").expect("a pdf");
        let (ok, detail) = super::apply("page=3;lock=1;file=a.pdf", &received);
        assert!(ok, "{detail}");
        let port: u16 = std::fs::read_to_string(dir.join("reader.port"))
            .expect("the port the reader writes")
            .trim()
            .parse()
            .expect("a port");

        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the reader answers");
        stream
            .write_all(b"GET /state.json HTTP/1.1\r\nHost: x\r\n\r\n")
            .expect("a request");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("an answer");
        assert!(answer.contains("\"page\":3"), "{answer}");
        assert!(answer.contains("\"locked\":1"), "{answer}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
