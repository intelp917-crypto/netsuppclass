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
  read by 2.0.
- A new message, or a change to an existing one, is a protocol change: the
  version moves and `docs/STATUS.md` records which version carries it.

## Messages

Version 2 begins with one message pair:

| kind | message | body |
|---|---|---|
| 1 | `Ping { nonce }` | `u8 kind`, `u64 nonce`, big endian |
| 2 | `Pong { nonce }` | `u8 kind`, `u64 nonce`, big endian |

Every later message (hello, health, thumbnail, command, file chunk, policy,
lesson) is added with its own test and its own row in this table, in the
milestone that builds it. `docs/STATUS.md` lists what exists today.

## Discovery packet (separate from the frame)

Discovery uses one UDP datagram of its own, because it must be read by a
program that does not yet know who is calling:

```text
magic "NS2D" (4) | device id (16) | control port (2) | role (1) | name length (1) | name (<=64, UTF-8)
```

The role byte is 0 when the computer has not chosen a role yet, 1 for the
teacher and 2 for the student. A peer that stops announcing for 20 seconds is
gone from the table.
