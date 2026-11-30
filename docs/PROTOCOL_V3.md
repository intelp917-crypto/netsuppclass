# Protocol version 3 — file transfer resume

The protocol moved from **2** to **3**. The only change is one new message: `FileResume`. Framing,
handshake, channels and the other messages live in
[`NETWORK_PROTOCOL.md`](NETWORK_PROTOCOL.md) and [`PROTOCOL_V2.md`](PROTOCOL_V2.md).

## 1. Upgrade rule

* `PROTOCOL_VERSION = 3` and `MIN_SUPPORTED_VERSION = 3`; the reader and handshake still check a
  range, not an equality.
* Versions 2 and 1 are refused during the handshake with `Error 426`. The forced upgrade is
  deliberate: an old console does not know `FileResume` and would close the session, so a
  half-compatible mode has no meaning.
* The new message was appended at the end of `Message`; earlier tags are unchanged.

## 2. The `FileResume` message

```rust
pub struct FileResume {
    pub id: u64,       // the FileOffer id
    pub received: u64, // verified bytes the receiver already has
}
```

Files channel; it is the receiver's answer to `FileOffer`, just like `FileAccept`.

Rules:

1. The receiver sends `FileResume` only when it holds a partial file with the **same content**
   (`sha256` and `size` identical) and its prefix has been hash-verified.
2. `received` must be a multiple of `FILE_CHUNK_SIZE` (256 KiB) and ≤ `size`. An invalid value ⇒
   the sender sends `FileAbort` and the transfer is "failed".
3. The sender continues from `received`; the next chunk index is `received / FILE_CHUNK_SIZE`. If
   `received == size`, only `FileComplete` is sent.
4. After `FileResume` the receiver waits for chunks and verifies the whole `sha256` at the end; not a
   single byte is sent twice.

## 3. Keeping the prefix on the receiving side

* Data lives in `<received>/.parts/<sha16>-<size>.part` with state beside it
  (`<sha16>-<size>.json`); the key is built from the hash and size, never from the file name.
* Every 8 chunks an atomic checkpoint is written (temporary file + rename). If the process is killed
  mid-way, bytes past the last checkpoint are truncated on restart, so nothing unhashed survives.
* On restart the prefix is re-read from disk and re-hashed; if the file is shorter than the
  checkpoint, or the hash/size no longer reads, the prefix is discarded and the transfer starts at
  zero.
* A successful finish or `FileAbort` deletes the temporary file and checkpoint. A disconnect
  **keeps** them so the next offer can resume.
* Partial files older than 24 hours are removed when the agent starts.

## 4. Tests

`cargo test -p netsupp-agent` covers: a two-chunk receive, resume from a checkpoint, a prefix with a
different hash refused, a prefix shorter than the checkpoint refused, a bad CRC, the extension/size
policy and no overwrite of an existing file. `tools/e2e.ps1` cuts a 12 MiB transfer mid-flight by
closing the agent, starts it again and confirms the agent audit records the resume and that both
SHA-256 values match.