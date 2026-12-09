# Protocol — NetSupp 2.5

## One frame

```text
offset  size  field
0       4     magic "NS2\0" (0x4E 0x53 0x32 0x00)
4       2     version, big endian (this build writes and reads 5)
6       4     body length, big endian, at most 4 MiB
10      n     body
```

The body limit in this build is 4 MiB (`netsupp-protocol::frame::MAX_BODY`),
so a frame that says a larger body is refused before it is buffered. The
classroom socket also checks the magic, the version and the length in its own
header reader before allocating the body. Two frames in one TCP stream are
read one after another: `Frame::decode` returns both the frame and the number
of bytes it used.

## Version policy

- A frame whose version is not exactly 6 is refused with
  `ProtocolError::Version`, never guessed at, so an old program cannot misread
  a newer message and a newer program cannot silently accept an old one.
- Version 2 was the first version of the 2.0 tree; the 1.19 wire format is not
  read by 2.x. Version 3 dropped the class code from the hello. Version 4
  widened the body length to 32 bits and moved the live screen from raw RGB
  to H.264. Version 5 adds the challenge, the Ed25519 signed hello and the
  signed discovery announcement; it is not compatible with version 4. Version
  6 cuts the live screen into horizontal tiles carried in one message and adds
  the student's keyframe request; it is not compatible with version 5.
- A new message, or a change to an existing one, is a protocol change: the
  version moves and `docs/STATUS.md` records which version carries it.

## Messages

Version 6:

| kind | message | body |
|---|---|---|
| 1 | `Ping { nonce }` | `u8 kind`, `u64 nonce`, big endian |
| 2 | `Pong { nonce }` | `u8 kind`, `u64 nonce`, big endian |
| 3 | `Challenge { nonce }` | `u8 kind`, 32-byte nonce chosen by the console for this connection |
| 10 | `Hello { version, device, name, public_key, signature }` | `u8 kind`, `u16 version`, device id (16), `u8 name length` + name (<=64), 32-byte Ed25519 public key, 64-byte signature |
| 11 | `Welcome { accepted, reason }` | `u8 kind`, `u8 accepted`, `u8 reason length` + reason (<=255) |
| 12 | `Health { uptime_secs, user }` | `u8 kind`, `u64 uptime`, `u8 name length` + user (<=64) |
| 13 | `Thumbnail { width, height, data }` | `u8 kind`, `u16 width`, `u16 height`, then one JPEG of the screen (at most 300,000 bytes) |
| 32 | `Screen { width, height, seq, keyframe, parts }` | `u8 kind`, `u16 width`, `u16 height`, `u32 seq`, `u8 keyframe`, `u8 tile count`, then for each tile `u16 top`, `u16 rows`, `u32 length` and that many bytes of one H.264 Annex-B access unit; zero width is the end of a share and carries no data and no tile count |
| 33 | `ScreenKeyframe` | `u8 kind` only: the student's decoder lost the picture and asks the console for a fresh keyframe |
| 20 | `Command { id, kind, text }` | `u8 kind`, `u64 id`, `u8 kind length` + kind (<=32), `u8 text length` + text (<=255) |
| 21 | `CommandResult { id, ok, detail }` | `u8 kind`, `u64 id`, `u8 ok`, `u8 detail length` + detail (<=255) |
| 22 | `FileOffer { id, name, size, sha256 }` | `u8 kind`, `u64 id`, `u8 name length` + name (<=128), `u64 size`, `u8 hash length` + hex hash (64) |
| 23 | `FileChunk { id, offset, data }` | `u8 kind`, `u64 id`, `u64 offset`, `u16 length`, data (<=48 KiB) |
| 24 | `FileDone { id }` | `u8 kind`, `u64 id` |
| 25 | `FileResult { id, ok, detail }` | `u8 kind`, `u64 id`, `u8 ok`, `u8 detail length` + detail (<=255) |
| 26 | `AskHelp { text }` | `u8 kind`, `u8 text length` + text (<=255) |
| 27 | `Lesson { id, title, text }` | `u8 kind`, `u64 id`, `u8 title length` + title (<=64), `u16 text length` + text (<=1024) |
| 28 | `LessonResult { id, ok, detail }` | `u8 kind`, `u64 id`, `u8 ok`, `u8 detail length` + detail (<=255) |
| 29 | `Assignment { id, title, text, due_ms }` | `u8 kind`, `u64 id`, `u8 title length` + title (<=64), `u16 text length` + text (<=1024), `u64 due_ms` |
| 30 | `AssignmentResult { id, ok, detail }` | `u8 kind`, `u64 id`, `u8 ok`, `u8 detail length` + detail (<=255) |
| 31 | `Inventory { hostname, os, ip, user, room, battery_percent, wifi_ssid, wifi_signal, usb_count }` | `u8 kind`, named fields with `u8` lengths, optional numbers as `u8`/255 |

The concrete `Command` kinds in this build are `info`, `lock`, `message`,
`unlock` and `pdf`. A kind outside that list is refused with `ok=false`.

## Handshake

The console speaks first with a fresh 32-byte `Challenge`. The student signs
`"NetSupp hello v5\0"`, the nonce, the version, the device id, the public key
and the name with the Ed25519 key whose SHA-256 first 16 bytes are the claimed
device id. A recorded hello cannot be replayed on another connection because
the nonce changes. The first signed hello from an unknown computer is stored
as **not authorized**; the teacher approves it in the window before it
receives any picture, command or file. A later hello with a different key for
the same device id is refused.

The handshake proves which key is on the other end; it does not encrypt the
session. Pictures, commands, files and names still cross the classroom LAN in
plain TCP, so a program that can read that LAN can read them. Pinning the
teacher key on the student and approving a new device on the console stop an
unauthorized program from joining, not a network eavesdropper.

## Payloads

The thumbnail is a JPEG, not raw RGB: the student samples the screen to
640 × 360, encodes it at quality 60 (about 20–30 KB) and sends one a second.
A thumbnail over 300,000 bytes, or one with a zero size, is refused.

The teacher's live screen is the other direction and is compressed: `Screen`
carries one picture as two H.264 access units, thirty a second, at the
screen's own shape inside a 1920 × 1080 box (a 1440p desktop travels as
1920 × 1080, a lab screen at its own size), with 0.2 bit per pixel per picture
as the bitrate target — 12.4 Mbit/s at 1920 × 1080. Each half is a complete
picture of 1920 × 540 encoded on its own core, and the halves are sent together
so a student draws a whole frame or nothing. The first picture of a share and every thirtieth picture are
keyframes; a student that joins asks for one immediately, and a student whose
decoder lost the chain — a replaced picture, a corrupt one — sends
`ScreenKeyframe` and gets one at the next frame instead of waiting for the GOP
boundary. The `keyframe` flag is a hint: a student can also find the IDR by its
NAL type. A picture that does not change is not sent at all, and an empty frame
ends the share.

A file is one offer, many chunks and one `FileDone`, and the student answers
exactly once with `FileResult`. The offer's `size` and `sha256` are the
promise: the student writes into `.part` under its own `received/` folder,
checks the size and the SHA-256 after the last chunk, and only then renames
the file. A chunk over 48 KiB, a chunk out of order or a hash that does not
match refuses the file and leaves no part behind. The limit is 64 MB per file;
a larger offer is refused before anything is written.

A lesson is one `Lesson` and one `LessonResult`, with the same id rule as a
command. The title is short (64 bytes) and the body gets two length bytes
instead of one, so a lesson can hold a few paragraphs (1024 bytes) rather
than a single line. The student writes `lessons/<id>-<safe title>.txt`,
where a title cannot carry a separator and the id in front keeps the name
unique; it answers with the path it wrote or the reason it refused. The
console keeps the title it sent and fills in each student's answer on its
card, because the answer itself only carries the id.

An assignment is the same shape with a `due_ms` deadline; the student saves
it either way and the answer says whether it arrived in time. `AskHelp` is
the student asking the teacher for help. A request made while the teacher is
away waits on the student's own disk (`asks.queue`), so a classroom that is
away for a while loses nothing; the student sends them in order on the next
join.

Every later message (policy, …) is added with its own test and its own row in
this table, in the milestone that builds it. `docs/STATUS.md` lists what
exists today.

## Ports

| port | protocol | who listens |
|---|---|---|
| 47821 | UDP discovery | the teacher's console |
| 47822 | TCP frames | the teacher's console |
| 47830 | HTTP (reserved) | nothing yet |

The console binds discovery and control on every address by default, because
a broadcast that arrived on the lab adapter is not heard on loopback. A school
can narrow it with `listen_address`; the installer opens the firewall for the
per-machine install.

## Discovery packet (separate from the frame)

Discovery uses one UDP datagram of its own, because it must be read by a
program that does not yet know who is calling:

```text
magic "NS2D" (4) | device id (16) | control port (2) | role (1) | name length (1) | name (<=64, UTF-8) | public key (32) | signature (64)
```

The role byte is 0 when the computer has not chosen a role yet, 1 for the
teacher and 2 for the student. A peer that stops announcing for 20 seconds is
gone from the table.

The public key and the signature cover every field before them. A receiver
verifies both `device == H(public_key)[..16]` and the signature before it
uses the control port or the name. The student pins the first valid teacher
key in its settings and ignores a different teacher key until the key is
cleared on purpose.
