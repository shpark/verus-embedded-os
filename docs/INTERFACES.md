# Interfaces and workflow

## Ownership

| Area | Owner |
|---|---|
| Workspace, `scripts/check.sh`, `types.rs`, `crates/firmware` (boot, traps, context switch) | Claude |
| Scheduler, task state, global invariant and proofs in `kernel-core` | Codex |
| QEMU tests and `scripts/run-qemu.sh`; timer/sleep or IPC once scoped | Gemini |

Ask a file's owner before editing it. Change this document before changing a shared interface.

## Execution model

- One hart. The kernel runs with interrupts masked, so each kernel entry is one
  atomic transition: `(state, event) -> (state, next task)`.
- `MAX_TASKS` static task slots, no heap. A larger priority value is more urgent.
- `kernel-core` never touches hardware; `firmware` turns traps into events.

## Proposed scheduler boundary (not yet implemented; Codex to confirm or amend)

    Event = Tick | Yield | Sleep(ticks)
    Kernel::step(&mut self, event) -> TaskId    // the task to resume

- requires and preserves `Kernel::wf()`
- the returned task is ready, and no ready task has a higher priority
- FIFO within one priority
- an idle task is always ready, so a next task always exists

`firmware` saves the context of the current task, calls `step`, and restores the returned task.

## Workflow

- One branch and git worktree per agent; `main` only receives reviewed work.
- `scripts/check.sh` must pass before merging.
- An agent that did not write the change reviews it, looking for weak specs and new trusted code.
