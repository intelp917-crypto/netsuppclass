# Security — NetSupp 2.0

## Identity

Every computer owns an Ed25519 key pair (`netsupp-crypto`). Its public key is
its name on the network, and the first 16 bytes of the SHA-256 of the public
key are its device id (`netsupp_core::DeviceId`). A computer cannot claim
another's id without the private key, so the id in the audit log is not a
name anybody can type.

A seed is a secret. It is never written to the log, never sent on the wire and
never stored next to the audit trail.

## What is built today (M0)

- Ed25519 signing and strict verification (`verify_strict`), so a signature is
  bound to one message and one key.
- A fresh seed from the system random generator (`getrandom`).
- A device id derived deterministically from the public key.
- A hash-chained audit trail: changing, removing or adding one entry breaks the
  chain at that index (`netsupp-audit`).
- The wire reader refuses a newer protocol version and an oversized frame
  before it buffers the body (`netsupp-protocol`).

## What security milestone M2 still owes

Honest list, not a promise:

- The seed is stored in memory today, so the identity changes when the program
  restarts unless the caller stores the seed. M2 stores it under the machine's
  own protection (DPAPI, machine scope) and derives the device id from the
  machine (`MachineGuid`), so a Deep Freeze restore keeps the same identity.
- The teacher's public key is pinned at enrollment in M2; today a key is only
  checked as a valid Ed25519 key, not as the key of this class.
- The class code is an HMAC over a one-time code in M2; today the field exists
  in `settings.json` and is not yet used by a handshake.
- The session handshake (X25519 ephemeral key, AEAD with directional
  counters) is not built; M2 owns it.
- The audit trail is in memory today; M2 writes one JSON line per entry and
  reloads the chain on start.

## Threats this design answers

- **A student claims to be another student:** the device id comes from a key
  the student does not own.
- **A changed audit line:** the chain breaks at that index.
- **A newer protocol message read by an older program:** the version is
  refused before the body is read.
- **A frame that asks for more memory than agreed:** the 64 KiB limit is
  checked before the body is buffered.

## Threats this design does not answer yet

- A program that runs as an administrator on the student's own machine can
  stop the agent and edit its own data; a signed kernel driver is what closes
  that hole, and this machine has no WDK to build one. `docs/STATUS.md` says so.
- The network itself is not encrypted by 2.0 yet: TLS is not used, and the
  AEAD of the session handshake arrives in M2.
