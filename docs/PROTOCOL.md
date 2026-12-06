# Protocol — NetSupp 2.0

## One frame

```text
offset  size  field
0       4     magic "NS2\0" (0x4E 0x53 0x32 0x00)
4       2     version, big endian (this build writes and reads 2)
6       2     body length, big endian, at most 65535
8       n     body
```

The body limit in this build is 64 KiB (`netsupp-protocol::frame::MAX_BODY`),
so a frame that says a larger body is refused before it is buffered. Two
frames in one TCP stream are read one after another: `Frame::decode` returns
both the frame and the number of bytes it used.

## Version policy

- A frame that says a version newer than the build speaks is refused with
  `ProtocolError::Version`, never guessed at, so an old program cannot misread
  a newer message.
- Version 2 is the first version of the 2.0 tree; the 1.19 wire format is not
  read by 2.0. Version 3 dropped the class code from the hello. Version 4
  widened the body length to 32 bits and moved the live screen from raw RGB
  to H.264.
- A new message, or a change to an existing one, is a protocol change: the
  version moves and `docs/STATUS.md` records which version carries it.

## Messages

Version 4 so far:

| kind | message | body |
|---|---|---|
| 1 | `Ping { nonce }` | `u8 kind`, `u64 nonce`, big endian |
| 2 | `Pong { nonce }` | `u8 kind`, `u64 nonce`, big endian |
| 10 | `Hello { version, device, name }` | `u8 kind`, `u16 version`, device id (16), `u8 name length` + name (<=64) |
| 11 | `Welcome { accepted, reason }` | `u8 kind`, `u8 accepted`, `u8 reason length` + reason (<=255) |
| 12 | `Health { uptime_secs, user }` | `u8 kind`, `u64 uptime`, `u8 name length` + user (<=64) |
| 13 | `Thumbnail { width, height, data }` | `u8 kind`, `u16 width`, `u16 height`, then one JPEG of the screen (at most 300,000 bytes) |
| 32 | `Screen { width, height, seq, keyframe, data }` | `u8 kind`, `u16 width`, `u16 height`, `u32 seq`, `u8 keyframe`, then one H.264 Annex-B access unit to the end of the body; zero width is the end of a share and carries no data |
| 20 | `Command { id, kind, text }` | `u8 kind`, `u64 id`, `u8 kind length` + kind (<=32), `u8 text length` + text (<=255) |
| 21 | `CommandResult { id, ok, detail }` | `u8 kind`, `u64 id`, `u8 ok`, `u8 detail length` + detail (<=255) |
| 22 | `FileOffer { id, name, size, sha256 }` | `u8 kind`, `u64 id`, `u8 name length` + name (<=128), `u64 size`, `u8 hash length` + hex hash (64) |
| 23 | `FileChunk { id, offset, data }` | `u8 kind`, `u64 id`, `u64 offset`, `u16 length`, data (<=48 KiB) |
| 24 | `FileDone { id }` | `u8 kind`, `u64 id` |
| 25 | `FileResult { id, ok, detail }` | `u8 kind`, `u64 id`, `u8 ok`, `u8 detail length` + detail (<=255) |
| 26 | `AskHelp { text }` | `u8 kind`, `u8 text length` + text (<=255) |
| 27 | `Lesson { id, title, text }` | `u8 kind`, `u64 id`, `u8 title length` + title (<=64), `u16 text length` + text (<=1024) |
| 28 | `LessonResult { id, ok, detail }` | `u8 kind`, `u64 id`, `u8 ok`, `u8 detail length` + detail (<=255) |

Nothing is typed: the agent announces itself and the console takes it in.
Version 3 dropped the class code that version 2 carried in the hello; the
console records the device on its first hello and greets it as a returning
machine on every later one. A signature that lets a console turn a stranger
away is the security milestone.

The thumbnail is a JPEG, not raw RGB: the student samples the screen to
640 × 360, encodes it at quality 60 (about 20–30 KB) and sends one a second.
The old raw 160 × 90 picture was 43,200 bytes; this is sixteen times the
pixels for less traffic. A thumbnail over 300,000 bytes, or one with a zero
size, is refused.

The teacher's live screen is the other direction and is compressed: `Screen`
carries one H.264 access unit, ten a second, at up to 1280 × 720. The first
picture of a share and every tenth picture are keyframes (the `keyframe` flag
is a hint; a student can also find the IDR by its NAL type), so a student that
joins late waits at most one second for a picture it can decode. A picture
that does not change is not sent at all, and an empty frame ends the share.

A file is one offer, many chunks and one `FileDone`, and the student answers
exactly once with `FileResult`. The offer's `size` and `sha256` are the
promise: the student writes into `.part` under its own `received/` folder,
checks the size and the SHA-256 after the last chunk, and only then renames
the file. A chunk over 48 KiB, a chunk out of order or a hash that does not
match refuses the file and leaves no part behind. The limit is 64 MB per file;
a larger offer is refused before anything is written.

The `Command` id lets the answer be matched to the order, and `ok=false`
carries the reason as text the teacher reads on the device card. This
milestone defines four kinds: `info` (name, uptime and user), `lock` and
`message` (the teacher's text, up to 255 characters, shown on the student's
screen until a click) and `unlock` (the window goes away). A kind outside
these four, or a text over the limit, is refused with `ok=false`; a policy
is a later command with its own window work.

A lesson is one `Lesson` and one `LessonResult`, with the same id rule as a
command. The title is short (64 bytes) and the body gets two length bytes
instead of one, so a lesson can hold a few paragraphs (1024 bytes) rather
than a single line. The student writes `lessons/<id>-<safe title>.txt`,
where a title cannot carry a separator and the id in front keeps the name
unique; it answers with the path it wrote or the reason it refused. The
console keeps the title it sent and fills in each student's answer on its
card, because the answer itself only carries the id.

`AskHelp` is the student asking the teacher for help. A request made while
the teacher is away waits on the student's own disk (`asks.queue`), so a
classroom that is away for a while loses nothing; the student sends them in
order on the next join, and the teacher shows the last one on the device
card. The student asks; the teacher sees the request and acts.


Every later message (policy, …) is added
with its own test and its own row in this table, in the milestone that builds
it. `docs/STATUS.md` lists what exists today.

## Ports

| port | protocol | who listens |
|---|---|---|
| 47821 | UDP discovery | the teacher's console |
| 47822 | TCP frames | the teacher's console |
| 47830 | HTTP (reserved) | nothing yet |

In M2 the console binds discovery and control on **loopback** only, so the
Windows Firewall is never opened by a test. Binding every address is a
separate decision with its own firewall rule, recorded in `docs/SECURITY.md`.

## Security of the class code

M2 compares the six-character code as text. That is enough to keep a student
in the wrong room out, and it is not enough against a program that reads the
network: the code crosses the socket unencrypted and the hello is not signed.
The security milestone pins the teacher's public key at enrollment and signs
the hello; until `docs/STATUS.md` says that row is ✅, this paragraph is the
honest description.

## Discovery packet (separate from the frame)

Discovery uses one UDP datagram of its own, because it must be read by a
program that does not yet know who is calling:

```text
magic "NS2D" (4) | device id (16) | control port (2) | role (1) | name length (1) | name (<=64, UTF-8)
```

The role byte is 0 when the computer has not chosen a role yet, 1 for the
teacher and 2 for the student. A peer that stops announcing for 20 seconds is
gone from the table.
