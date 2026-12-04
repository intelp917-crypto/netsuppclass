# Surviving Deep Freeze

Computer labs are often protected by Faronics Deep Freeze: every change written after the
machine is frozen is gone after the next reboot, and `C:\ProgramData` is restored to the state
it had when the image was frozen.

That is exactly where this program used to keep everything it needed: the device identity
(`identity.bin`), the pinned console key, the policy, the audit log and the class code. A frozen
lab therefore looked like a brand-new device every morning: the teacher had to install again, type
the code again and approve the machine again.

## What changed

1. **The identity is derived from the machine, not stored.** The signing seed and the device id are
   SHA-256 derivations of `HKLM\SOFTWARE\Microsoft\Cryptography\MachineGuid` plus the computer name
   (`crates/netsupp-windows-compat/src/machine.rs`,
   `netsupp_security::Identity::machine`). A wipe of `C:\ProgramData` cannot change the device id
   or the public key, so the console sees the same device and keeps its name, place and history.
2. **The class code is written twice by the installer.** Once in the data folder (as before) and
   once next to `netsupp-agent.exe` (`agents/netsupp-setup/src/install.rs`). The installation
   folder is part of the frozen image. When the data folder is restored, the agent finds no
   `agent.json`, takes the code from beside the executable and enrolls itself again.
3. **Enrollment stays automatic.** The teacher console already admits a device that proves the
   class code without a click (`require_approval = false` by default), so the sequence after a
   reboot is: same device id → proved code → admitted → policy and watch restored.
4. **The console shows the state.** The health report carries `deep_freeze`, and the device panel
   shows «دیپ‌فریز: فعال» so the teacher can tell a protected machine at a glance.

## Verified on this machine

- `cargo test --workspace` green, including new tests that the same fingerprint twice gives the
  same device and key, that a different fingerprint does not, and that a wiped keystore folder
  derives the same device again.
- **End to end:** a temporary console, the installer's two `agent.json` files, a real agent writing
  to `C:\ProgramData\NetSupp`, then the data folder deleted (exactly what Deep Freeze restores):
  the restarted agent enrolled itself from the code beside the executable, the console kept **one**
  device with the **same id**, `authorized`, with no teacher click.

## What this trades away (read this before a pilot)

- The private seed is derivable from `MachineGuid`, which a local user can read. Anyone with local
  access to a machine can therefore reconstruct that device's key. The agent was never a security
  boundary without the kernel driver (`docs/SECURITY_MODEL.md`), and a local administrator could
  already copy or replace `identity.bin`; this does not make the machine stronger.
- The class code next to the program is readable by the students of that machine, so a student could
  use it to enroll another computer into the class. The console still only accepts devices that prove
  the code and are on the local network; rotate the code when a class ends (`netsupp-console
  rotate-code`), and set `allowed_console_ids` on machines that must not accept any other console.
- `deep_freeze` is detected from the known process names of Deep Freeze and its clones; a renamed
  build would show «غیرفعال» while still restoring the disk. The row is a notice, not a guarantee.
- A machine cloned from one image without `sysprep` keeps the same `MachineGuid`; the computer name
  is folded into the fingerprint, so renaming the clone is enough to separate them.
