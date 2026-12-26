# Trusted computing base

The proofs assume these are correct:

- Verus, its bundled Z3, `vstd`, and rustc
- All of `crates/firmware`: it is not verified, and it must meet the
  preconditions of the `kernel-core` functions it calls. In particular
  `Kernel::dispatched` must hold at each `step`; it does if the kernel is only changed
  through its own methods and no two kernel entries overlap
- Interrupt handlers, which are part of the application but run inside the kernel. A
  handler that does not serve its device, or runs for long, stops everything else
- The specification itself must say what we want: `spec.rs`, `sched::State` with its
  helpers above it, the statements in `theorems.rs`, and the contracts of the public
  methods of `Kernel`. Read these to judge the proof
- The linker scripts and the hardware, which so far is only QEMU. The ports rely on:
  - RISC-V `virt`: UART usable without setup, 10 MHz timer clock
  - arm64 `virt`: entry at EL1 with the MMU off, UART usable without setup for output.
    With the MMU off, memory has Device type, where atomic read-modify-write
    instructions need not work on real cores
  - `mps2-an505`: Secure state, 20 MHz system clock

`kernel-core` contains no `assume`, `admit` or `external_body`. `scripts/check.sh`
rejects these, both by a text search and with the verifier's `--no-cheating`. It runs
the firmware tests on debug and release builds.

Not covered:

- Starvation. A task runs only when no more urgent task is ready.
- Timing. Nothing is proven about how long a kernel entry takes, or how long a
  task waits for a mutex.
- Isolation. All tasks run privileged and can corrupt the kernel.
- Stack overflow. It stops the system. On Armv8-M the hardware catches it at once.
  Elsewhere it is detected at the next kernel entry, by checking the lowest words
  of the stack. By then memory below the stack is already damaged, and an
  overflow that skips those words is missed.
- Deadlock. A task cannot wait for itself, but tasks that lock mutexes in a
  cycle wait forever.
