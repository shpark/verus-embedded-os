# Trusted computing base

The proofs assume these are correct:

- Verus, its bundled Z3, `vstd`, and rustc
- All of `crates/firmware`: it is not verified, and it must meet the
  preconditions of the `kernel-core` functions it calls. In particular each kernel
  entry must end with `Dispatcher::resume`, and no two on the same core may overlap
- For contexts: the meaning of each `Op` in `context.rs`, its encoding, which a test
  compares with the assembler, and the few instructions around the programs. Also that
  the firmware puts only results and the next `pc` into a save area, and that the area
  is real memory. On
  Armv8-M also the registers that the hardware saves by itself
- For isolation: the functions in `protect.rs` that say what the hardware makes of PMP and
  MPU registers, those in `paging.rs` that say how arm64 walks page tables and reads its registers,
  that the firmware writes the words computed in both files to the right places, that tasks run unprivileged, and that every variable of the
  kernel lies in the section `.bss.kernel`. `check.sh` looks for strays
- On arm64 also the barriers and TLB flushes in `mmu.rs`: that no stale entry of the TLB survives a
  change of stacks, and that the MMU sees the tables as they were written. The rights of a page change
  while its entry is valid, without break-before-make; we believe that Arm allows this, but did not
  find the rule in the manual. The flushes act on the executing core only, which is enough because
  each core walks only its own tables
- Interrupt handlers, which are part of the application but run inside the kernel. A
  handler that does not serve its device, or runs for long, stops everything else
- With several cores, that each has its own instance of the kernel, which no other core
  touches: the proofs are about one instance and know no other. This rests on `arch::core`, and on
  the firmware giving each core its own part of every kernel variable: state, contexts, stacks, page tables.
  The lock of the console is the one kernel variable that cores share
- With several cores, that the task stacks and contexts of other cores are out of reach. `Layout`, and so the
  isolation theorem, describes only those of the executing core. The others are apart from all that a
  task gets because of the linker script and the way `tasks.rs` divides its arrays
- The start of the other cores: that each enters the kernel once, with interrupts masked, on its own
  stack, after core 0 has zeroed `.bss`, and leaves `.bss` alone
- The specification itself must say what we want: `spec.rs`, `sched::State` with its
  helpers above it, the statements in `theorems.rs`, the context and isolation theorems
  with the definitions they use, and the contracts of the public methods of `Kernel` and
  `Dispatcher`. Read these to judge the proof
- The linker scripts and the hardware, which is QEMU, one ESP32-C6 and one Raspberry Pi Pico 2. The ports rely on:
  - RISC-V `virt`: UART usable without setup, 10 MHz timer clock, and a software interrupt
    register for each hart, which starts it
  - RISC-V `virt` under OpenSBI (`qemu_virt_sbi`): entry as RISC-V Linux wants it, in S-mode, one
    hart, with paging off, at the address that the header asks for, which boot code checks.
    The firmware is trusted: it runs in M-mode, sets the timer, and passes on illegal
    instructions. No proof covers the page tables, which `arch/riscv_s/mmu.rs` computes. QEMU
    forgets translations with each change of `satp`, so no test notices a missing `sfence.vma`
  - arm64 `virt`: entry as arm64 Linux wants it: at EL2 or EL1, with the MMU and data cache
    off, the image clean to the point of coherency, and at the address that its header asks
    for. Boot code checks the level and the address. UART usable without setup for output.
    Firmware that stays at EL3, such as TF-A, is trusted too.
    For several cores also that PSCI, called by `smc`, starts them at EL2, and that memory looks the
    same to a core with its MMU on as to one with its MMU off, atomic accesses included. Real hardware
    would need cache maintenance there. Under a hypervisor that offers PSCI only by `hvc`, and
    whenever the kernel is entered at EL1, only one core is supported.
    The proof of the page tables needs that no second stage of translation is on. When entered at
    EL2, boot code turns it off. When entered at EL1, that is up to the software at EL2. Boot
    code also sets `TCR2_EL1` to 0 where it exists, since it can change what page table entries mean
  - `mps2-an505`: Secure state, 20 MHz system clock
  - ESP32-C6: 40 MHz crystal, the pins of UART0 as they are at reset, and that nothing
    runs on its second, low-power CPU, which the PMP does not limit
  - Pico 2: 12 MHz crystal, and that its second core stays in the boot ROM, which nothing in
    the kernel limits. By default, Secure tasks on Arm pass the chip's own filters
    to most devices, so there only the MPU keeps them away
  - `pico2-usb`: the USB controller can access no memory but its own, and `rp2350_usb.rs`
    runs only in kernel entries, which do not interrupt each other. A fault inside it
    shows only as an exit status
- That nothing gets around the protection of the CPU: no task controls a device that
  can access memory by itself, and the linker script gives no byte two addresses

`kernel-core` contains no `assume`, `admit` or `external_body`. `scripts/check.sh`
rejects these, both by a text search and with the verifier's `--no-cheating`. It runs
the firmware tests on debug and release builds.

Not covered:

- Missing memory barriers between cores. No test here would show them all: several cores were only
  tried in QEMU on an x86 host, which reorders less than RISC-V and arm64 allow.
- What tasks of different cores do to each other through the variables of the application, or by using
  one `Mutex` from two cores, which its contract forbids.
- Starvation. A task runs only when no more urgent task is ready.
- Timing. Nothing is proven about how long a kernel entry takes, or how long a
  task waits for a mutex.
- Damage within the rights of a task. Any task can write the variables of the
  application, use every kernel object, print, switch the LED, and shut the system down. The
  idle task and interrupt handlers are privileged.
- Overflow of the kernel's own stack, which has no guard except on Armv8-M. There the CPU
  stops it (MSPLIM), and the kernel reports a crash. With several cores, the stack of the next
  core comes right below.
- What a crash of the kernel leaves behind. A program in flash starts again, and no task is told.
- That reporting a crash works. A second fault while doing so ends the program too, but on
  Armv8-M not if the first came before the tasks started or after a panic: there the CPU locks up,
  and nothing restarts it.
- Errors that the memory system reports late, such as SError on arm64. They stop the system.
- Erratum CPU-863 of the ESP32-C6: a misaligned load from code or constants, followed by a store,
  can count as a fault. It stops the task although it did nothing wrong. Compiled Rust should
  not contain such loads.
- With the feature `clock`, which only the image `latency` needs, a system call that reads a fine
  clock. It helps a task to learn from timing what others do.
- Side channels, and registers of the CPU that a chip leaves open to tasks. On the ESP32-C6
  these are performance counters, two registers for pins, and those of user-level interrupts,
  which the kernel keeps off. Tasks can pass values to each other through them.
- 2-byte instructions at the edges of the code region on Hazard3, the RISC-V core of the RP2350,
  where the chip differs from `Pmp::allows`. Both effects were measured on it. A task can execute,
  but not read, the 2 bytes before the region: keep kernel memory away from there. And an
  instruction in the last 2 bytes can count as a fault if the stack of the task comes
  right after: keep stacks away from there. `link/pico2.ld` does both.
- Deadlock. A task cannot wait for itself, but tasks that lock mutexes in a
  cycle wait forever.
