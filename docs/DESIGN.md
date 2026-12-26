# Design

A fixed set of tasks shares one core. The most urgent ready task runs, and tasks
of equal priority take turns at each tick. Tasks synchronise through semaphores,
mutexes and message queues. Everything is allocated statically.

![Layers of the kernel](figures/layers.svg)

Only the grey part is verified. It has no `unsafe` code and never touches hardware.

## Kernel entries

A timer tick or a system call enters the kernel. The architecture layer saves the
context of the running task, `Kernel::step` updates the kernel state and picks a
task, and the architecture layer restores that task's context.

![A tick preempts a task](figures/preemption.svg)

Interrupts stay masked while the kernel runs, so each entry is one indivisible
step of the verified state machine. Grey: running. Empty box: ready. Illustrative times.

![Saved context of a task](figures/frames.svg)

Each port keeps the whole context on the task's own stack, so a context is one
pointer. Grey: written by the hardware on exception entry.

## Task states

![States of a task](figures/task-states.svg)

- `sleep(n)` ends on exactly the `n`th tick. The first tick may come at any
  moment, so the delay lies between `n - 1` and `n` periods.
- A task blocks when it asks for something unavailable: a unit of an empty
  semaphore, a held mutex, room in a full queue, or a message from an empty one.
- When it becomes available, it goes straight to the waiter with the highest
  priority, or the one waiting longest if several share it. No other task can
  take it in between.

There are no timeouts on blocking calls, and interrupt handlers cannot use kernel objects.

## Priority inheritance

A task runs at the highest priority among itself and all tasks that wait for a
mutex it holds, directly or through a chain of mutexes.

![Priority inheritance through two mutexes](figures/inheritance.svg)

Mid outranks low and link, yet waits: both inherit the priority of high while high
depends on them. Grey: running. Empty box: ready. Line: blocked or asleep.
Illustrative times, in the order of the test `src/bin/mutex.rs`.

## What is proven

![What the proof says](figures/refinement.svg)

`State` in `kernel.rs` is the abstract kernel state, and `next` says which states
may follow on an event. `Kernel::step` is proven to refine `next`, for every state
and event, on 32-bit and 64-bit targets. It cannot panic, overflow or index out of
bounds, and it terminates. About the abstract states, these are proven:

| Property | Where |
|---|---|
| The running task is ready, and no ready task outranks it | `sched::chosen_is_ready_and_highest` |
| The idle task runs only when no other task is ready | `sched::idle_runs_last` |
| A sleep ends on exactly the requested tick | `kernel::sleep_is_exact` |
| No task waits for something that is available | `kernel::no_lost_wakeup` |
| While a mutex holder is ready, nothing less urgent than any of its waiters runs | `kernel::no_priority_inversion` |
| A boost ends with its cause | `kernel::no_stale_boost` |

That messages keep their order and that no semaphore unit is lost can be read off
`send`, `receive`, `sem_take` and `sem_give` directly.

`scripts/mutants.py` plants bugs in the kernel, one at a time, and checks that
the proofs reject each one. [TRUSTED.md](TRUSTED.md) lists what the proofs do not cover.
