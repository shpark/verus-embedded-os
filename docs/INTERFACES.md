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
| `firmware/src/board/<machine>` | Console, timer, interrupt controller, exit | nothing |

The contracts are at the top of `arch/mod.rs` and `board/mod.rs`. To add a
target, implement both, add a linker script, and list the target in
`rust-toolchain.toml`, `.cargo/config.toml`, `scripts/run-qemu.sh` and `scripts/check.sh`.

| Target | Machine (QEMU) | Status |
|---|---|---|
| RV32IMAC | `virt` | works |
| RV64IMAC | `virt` | works |
| arm64 (EL1) | `virt` | works |
| Armv8-M Mainline (Secure) | `mps2-an505` | works |

`kernel-core` must stay free of `target_arch` and of assumptions about the
size of `usize`; the proofs then hold for 32-bit and 64-bit targets.

## Execution model

- One core. The kernel runs with interrupts masked, so each kernel entry is one
  atomic transition: `(state, event) -> (state, next task)`.
- On Armv8-M, SVCall, SysTick and device interrupts share one priority to keep this true. PendSV is not used.
- An interrupt handler runs inside such an entry and may cause several transitions.
- `MAX_TASKS` static task slots, no heap. Task 0 is the idle task.
- A larger priority value is more urgent. Level 0 belongs to the idle task alone.

## Kernel (`kernel_core::kernel`)

`spec.rs` says what the kernel does, `kernel.rs` implements it, and `theorems.rs`
derives properties from the specification alone.

    Kernel::new()                    only the idle task
    init_semaphore(index, units)     before start
    add_task(priority)               before start
    start() -> TaskId                first task to run
    step(event) -> TaskId            task to resume
    result(id) -> (Status, message)  valid when the task runs again
    accepts(event) -> bool           whether a `Signal` or `Post` would be carried out

`Event` is `Tick`, `Yield`, `Sleep`, `SemTake`, `SemGive`, `Lock`, `Unlock`,
`Send`, `Receive`, or from interrupt handlers `Signal` and `Post`. Those that can
block carry a `Limit`: `None`, or a number of ticks. See [DESIGN.md](DESIGN.md) for what each does and what is proven.

## Workflow

- One branch and git worktree per agent; `main` only receives reviewed work.
- `scripts/check.sh` must pass before merging. After changing `kernel-core`, run
  `scripts/mutants.py` too, and add a mutant for each new property.
- A change to `spec.rs` or to the statement of a theorem says why in its commit message.
- Compare changes in `arch` and `board` with the manuals: passing in QEMU is not enough.
- An agent that did not write the change reviews it, looking for weak specs and new trusted code.
