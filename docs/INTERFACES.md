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
| `firmware/src/board/<machine>` | Console, timer, exit | nothing |

The contracts are at the top of `arch/mod.rs` and `board/mod.rs`. To add a
target, implement both, add a linker script, and list the target in
`rust-toolchain.toml`, `.cargo/config.toml`, `scripts/run-qemu.sh` and `scripts/check.sh`.

| Target | Machine (QEMU) | Status |
|---|---|---|
| RV32IMAC | `virt` | works |
| RV64IMAC | `virt` | works |
| arm64 | `virt` | next |
| Armv8-M Mainline | `mps2-an505` | next |

`kernel-core` must stay free of `target_arch` and of assumptions about the
size of `usize`; the proofs then hold for 32-bit and 64-bit targets.

## Execution model

- One core. The kernel runs with interrupts masked, so each kernel entry is one
  atomic transition: `(state, event) -> (state, next task)`.
- On Armv8-M, SVC, SysTick and PendSV must share one priority to keep this true.
- `MAX_TASKS` static task slots, no heap. Task 0 is the idle task.
- A larger priority value is more urgent. Level 0 belongs to the idle task alone.

## Scheduler (`kernel_core::sched`)

    Kernel::new()                  only the idle task
    add_task(priority)             before start
    start() -> TaskId              first task to run
    step(event) -> TaskId          Event = Tick | Yield | Sleep(ticks)

`step` is proven to refine the transition relation `next`, which says:

- the chosen task is ready, no ready task outranks it, and it is the first of
  its priority in the FIFO ready queue
- every event except a sleep moves the running task to the back of the queue,
  behind any task that woke on the same tick, so tasks of one priority take turns
- the idle task runs only when every other task sleeps
- a sleep of `n` ticks ends on exactly the `n`th tick

## Workflow

- One branch and git worktree per agent; `main` only receives reviewed work.
- `scripts/check.sh` must pass before merging.
- An agent that did not write the change reviews it, looking for weak specs and new trusted code.
