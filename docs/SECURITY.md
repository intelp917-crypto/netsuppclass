# Security — NetSupp 2.5

## Identity

Every computer owns an Ed25519 key pair (`netsupp-crypto`). Its public key is
its name on the network, and the first 16 bytes of the SHA-256 of the public
key are its device id (`netsupp_core::DeviceId`). A computer cannot claim
another's id without the private key, so the id in the audit log is not a
name anybody can type.

A seed is a secret. It is never written to the log, never sent on the wire and
never stored next to the audit trail.

## What is built today

- Ed25519 signing and strict verification (`verify_strict`), so a signature is
  bound to one message and one key.
- The seed is stored under DPAPI in machine scope (`identity.dpapi`), so one
  computer keeps one identity across Windows users and a restart. A corrupt
  identity file is an error, not a silent new identity.
- The student signs a console-chosen 32-byte nonce in every hello (protocol
  version 5). A recorded hello cannot be replayed on another connection, the
  claimed device id must equal the hash of the signing key, and a changed key
  for a known device is refused.
- A new computer is **not** trusted on its first hello: the console stores it
  as unauthorized, shows it as «در انتظار تأیید», and only the teacher's
  approval (`approve_device`) lets it receive pictures, commands or files.
- The student pins the first valid teacher public key it hears in discovery.
  A different teacher key is ignored until the pinned key is cleared on
  purpose; the teacher's announcement itself is signed and verified.
- The wire reader refuses a version other than 5 and a body over 4 MiB before
  it allocates the body; the classroom socket checks the header separately.
- A hash-chained audit trail: changing, removing or adding one entry breaks the
  chain at that index (`netsupp-audit`). The file is written with one
  `write_all` and `sync_all`, and the in-memory chain moves only after the
  disk write succeeds.
- Settings and the identity file are written through a temporary file and a
  replace, so a crash leaves the old file or the new one, not half of either.
- The SQLite store uses a versioned schema (`user_version = 4`), a five-second
  busy timeout and a migration for the pinned public key. Sessions a killed
  console left open are closed on the next start.

## What is not encrypted

The session itself is plain TCP. Screen pictures, commands, lessons,
assignments, file names and file bytes can be read by a program that can read
the classroom LAN. The handshake and the device approval keep an unauthorized
program out; they do not stop a network eavesdropper. TLS or an authenticated
key exchange is a later milestone, not something this build claims.

## Threats this design answers

- **A student claims to be another student:** the device id comes from a key
  the student does not own, and the hello signature covers the nonce.
- **A recorded hello is replayed:** the console's nonce is different on every
  connection.
- **A stranger joins the class:** a first-seen device is unauthorized until
  the teacher approves it.
- **A different teacher is announced:** the student ignores a key that does
  not match its pinned teacher key.
- **A changed audit line:** the chain breaks at that index.
- **A frame that asks for more memory than agreed:** the 4 MiB limit is
  checked before the body is allocated.
- **A corrupt settings or identity file:** reading reports an error instead of
  silently replacing the identity or overwriting the file.

## Threats this design does not answer

- A program that runs as an administrator on the student's own machine can
  stop the agent and edit its own data; a signed kernel driver is what closes
  that hole, and this machine has no WDK to build one. `docs/STATUS.md` says so.
- The network is not encrypted: an eavesdropper on the LAN can read the
  session. Approval and signatures are authentication, not confidentiality.
- The lock window is not a security boundary: Ctrl+Alt+Del, Alt+Tab and the
  taskbar can get around it. It is a classroom signal, and `docs/STATUS.md`
  says so.
