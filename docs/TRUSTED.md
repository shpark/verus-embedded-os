# Trusted computing base

The proofs assume these are correct:

- Verus, its bundled Z3, `vstd`, and rustc
- All of `crates/firmware`: it is not verified, and it must meet the
  preconditions of the `kernel-core` functions it calls. In particular each kernel
  entry must end with `Dispatcher::resume`, and no two may overlap
- For contexts: the meaning of each `Op` in `context.rs`, its encoding, which a test
  compares with the assembler, and the few instructions around the programs. Also that
  the firmware puts only results and the next `pc` into a save area, and that the area
  is real memory. On
  Armv8-M also the registers that the hardware saves by itself
- For isolation: the functions in `protect.rs` that say what the hardware makes of PMP and
  MPU registers, that the firmware writes the words computed there, that the arm64 page
  tables are as `Layout::regions` says, that tasks run unprivileged, and that every variable of the
  kernel lies in the section `.bss.kernel`. `check.sh` looks for strays
- Interrupt handlers, which are part of the application but run inside the kernel. A
  handler that does not serve its device, or runs for long, stops everything else
- The specification itself must say what we want: `spec.rs`, `sched::State` with its
  helpers above it, the statements in `theorems.rs`, the context and isolation theorems
  with the definitions they use, and the contracts of the public methods of `Kernel` and
  `Dispatcher`. Read these to judge the proof
- The linker scripts and the hardware, which so far is only QEMU. The ports rely on:
  - RISC-V `virt`: UART usable without setup, 10 MHz timer clock
  - arm64 `virt`: entry at EL1 with the MMU off, UART usable without setup for output,
    and caches that need no invalidation before they are turned on
  - `mps2-an505`: Secure state, 20 MHz system clock
  - `pico2-usb`, tried only against models of the USB controller so far: the controller can
    access no memory but its own, and `rp2350_usb.rs` runs only in kernel entries,
    which do not interrupt each other
- That nothing gets around the protection of the CPU: no task controls a device that
  can access memory by itself, and the linker script gives no byte two addresses

`kernel-core` contains no `assume`, `admit` or `external_body`. `scripts/check.sh`
rejects these, both by a text search and with the verifier's `--no-cheating`. It runs
the firmware tests on debug and release builds.

Not covered:

- Starvation. A task runs only when no more urgent task is ready.
- Timing. Nothing is proven about how long a kernel entry takes, or how long a
  task waits for a mutex.
- Damage within the rights of a task. Any task can write the variables of the
  application, use every kernel object, print, and shut the system down. The idle task and
  interrupt handlers are privileged.
- Overflow of the kernel's own stack, which has no guard.
- Errors that the memory system reports late, such as SError on arm64. They stop the system.
- Side channels.
- Deadlock. A task cannot wait for itself, but tasks that lock mutexes in a
  cycle wait forever.
