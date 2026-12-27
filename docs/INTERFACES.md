# Interfaces and workflow

## Ownership

| Area | Owner |
|---|---|
| Workspace, `scripts/`, `kernel-core`, `firmware` | Claude |
| `scripts/qemu-test.py`, `tests/qemu` | Gemini |
| Review of specs and proofs | Codex |

Ask a file's owner before editing it. Change this document before changing a shared interface.

## Layers

| Layer | Contents | Depends on |
|---|---|---|
| `kernel-core` | Verified kernel state and transitions | nothing |
| `firmware/src/tasks.rs` | Stacks, contexts, system calls | `kernel-core`, `arch` |
| `firmware/src/arch/<family>` | Boot, traps, context switch | `board` |
| `firmware/src/board/<machine>` | Console, timer, interrupt controller, LED, exit | `arch::core` alone |

The contracts are at the top of `arch/mod.rs` and `board/mod.rs`. To add a board, write
`board/<name>.rs` and `link/<name>.ld` with its memory and `__cores`, and list the name in `build.rs`, in
`board/mod.rs` and as a feature in `Cargo.toml`. Without such a feature, the board is the
QEMU machine for the target. Build each board with its own `--target-dir`, since boards can
share a target. A new CPU family also needs a module in `arch/`, and its target in
`rust-toolchain.toml`, `.cargo/config.toml`, `scripts/run-qemu.sh` and `scripts/check.sh`.

| Target | Machine | Status |
|---|---|---|
| RV32IMAC | QEMU `virt` | works |
| RV32IMAC | ESP32-C6, on the chip | works from RAM; from flash, only `blinky` was tried |
| RV32IMAC and Armv8-M | Raspberry Pi Pico 2, on the chip | works from RAM with the USB console; from flash, only `blinky` on Arm was tried; the text on UART0 is untested |
| RV64IMAC, in M-mode | QEMU `virt` | works |
| RV64IMAC, in S-mode under OpenSBI | QEMU `virt`, feature `qemu_virt_sbi` | works, also as a Linux Image started by U-Boot; its page tables are not proven |
| arm64 (EL1 and EL0) | QEMU `virt` | works, also as a Linux Image started by U-Boot, with or without TF-A |
| Armv8-M Mainline (Secure) | QEMU `mps2-an505` | works |

`kernel-core` must stay free of `target_arch` and of assumptions about the
size of `usize`; the proofs then hold for 32-bit and 64-bit targets.

## Execution model

- Each core runs its own instance of the kernel, with its own tasks, semaphores, mutexes, queues, ticks and idle task. No kernel object is shared: tasks of different cores share only the application's variables, which must be atomics. A `Mutex` is for tasks of one core.
- `board::CORES` is 4 on the QEMU `virt` machines and 1 elsewhere. An application lists the tasks of cores 1, 2, ... in the `cores` clause of `app!`; core 0 starts those cores and leaves the others off. Device interrupts go to core 0.
- On its core, the kernel runs with interrupts masked, so each kernel entry is one
  atomic transition: `(state, event) -> (state, next task)`.
- On Armv8-M, SVCall, SysTick and device interrupts share one priority to keep this true. Faults come first, but only a task can cause one and go on. PendSV is not used.
- Tasks run unprivileged; only the idle task does not. A variable of the kernel must be in `.bss.kernel`.
- An interrupt handler runs inside such an entry and may cause several transitions.
- `MAX_TASKS` static task slots, no heap. Task 0 is the idle task.
- A larger priority value is more urgent. Level 0 belongs to the idle task alone.

## Kernel (`kernel_core`)

`spec.rs` says what the kernel does, `kernel.rs` implements it, and `theorems.rs`
derives properties from the specification alone. `dispatcher.rs` adds what a kernel
entry needs around it, `context.rs` has the programs that save and restore tasks,
`memory.rs` decides what tasks may access, and `protect.rs` turns that into words for
the registers of the memory protection. `paging.rs` does this for the page tables of arm64.

    Kernel::new()                       only the idle task
    init_semaphore(index, units)        before start
    add_task(priority)                  before start

    Dispatcher::new(kernel)             also returns the first task to run
    interrupt(event)                    `Tick`, `Signal` or `Post`
    call(event)                         any other, from the running task
    resume() -> (TaskId, result)        ends the entry: task to run, and what its call returns
    accepts(event) -> bool              whether a `Signal` or `Post` would be carried out

    Layout::check()                     at boot
    regions(task)                       what the task may access
    pmp(regions, bits, deny_rest)       PMP entries for RISC-V
    mpu(range, access)                  MPU region for Armv8-M
    level1, level2, level3              entries of the page tables for arm64
    page(address, access)               one page, to change stacks

`Event` is `Tick`, `Yield`, `Sleep`, `SemTake`, `SemGive`, `Lock`, `Unlock`,
`Send`, `Receive`, `Stop`, or from interrupt handlers `Signal` and `Post`. Those that can
block carry a `Timeout`: `None`, or a number of ticks. See [DESIGN.md](DESIGN.md) for what each does and what is proven.

## Workflow

- One branch and git worktree per agent; `main` only receives reviewed work.
- `scripts/check.sh` must pass before merging. Tests that need several cores are in
  `tests/qemu/smp.json`. After changing `kernel-core`, run
  `scripts/mutants.py` too, and add a mutant for each new property. After changing
  `firmware`, run `scripts/firmware-mutants.py`.
- A change to `spec.rs` or to the statement of a theorem says why in its commit message.
- Compare changes in `arch` and `board` with the manuals: passing in QEMU is not enough.
- An agent that did not write the change reviews it, looking for weak specs and new trusted code.
