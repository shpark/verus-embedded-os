# Design

A fixed set of tasks shares one core. The most urgent ready task runs, and tasks
of equal priority take turns at each tick. Tasks synchronise through semaphores,
mutexes and message queues. Everything is allocated statically.

![Layers of the kernel](figures/layers.svg)

Only the grey part is verified. It has no `unsafe` code and never touches hardware.

## Kernel entries

A timer tick, a device interrupt or a system call enters the kernel. The architecture layer saves the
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

## Time limits

Every blocking call can carry a limit of `n` ticks. It ends on exactly the `n`th
tick, counted like a sleep, unless the task gets what it waits for earlier. The
result tells which. A limit of zero means not to wait at all.

A call that gives up has no effect: no unit, message or mutex changes hands, and a
message that could not be sent stays unsent. If the task was waiting for a mutex,
the priority that the holder inherited from it is gone in the same step.

## Interrupt handlers

A handler runs inside the kernel, with interrupts masked. It serves its device and
may give units to semaphores and append messages to queues; each is one step of the
state machine. It cannot wait: what does not fit is refused, and the handler
decides what to do. The interrupted task keeps its place among the ready tasks. If
the handler woke a more urgent task, that one runs next, without waiting for a tick.

Handlers themselves are not verified, and they must be short: nothing else runs meanwhile.

## Priority inheritance

A task runs at the highest priority among itself and all tasks that wait for a
mutex it holds, directly or through a chain of mutexes.

![Priority inheritance through two mutexes](figures/inheritance.svg)

Mid outranks low and link, yet waits: both inherit the priority of high while high
depends on them. Grey: running. Empty box: ready. Line: blocked or asleep.
Illustrative times, in the order of the test `src/bin/mutex.rs`.

## What is proven

![What the proof says](figures/refinement.svg)

`State` in `spec.rs` is the abstract kernel state, and `next` says which state
follows on an event. `Kernel::step` is proven to refine `next`, for every state
and event, on 32-bit and 64-bit targets. It cannot panic, overflow or index out of
bounds, and it terminates. The functions that set the system up have exact
contracts too, so the first state is the configured one. Then `theorems.rs`
derives from `next` alone:

| Property | Where |
|---|---|
| The running task is ready, and no ready task outranks it | `sched::chosen_is_ready_and_highest` |
| The idle task runs only when no other task is ready | `sched::idle_runs_last` |
| Tasks of equal priority take turns: none gets ahead of one that is waiting | `no_overtaking` |
| A sleep of `n` ticks ends on exactly the `n`th tick | `sleep_lasts_n_ticks` |
| A wait with a limit ends on exactly the `n`th tick, or with success before | `wait_lasts_at_most_n_ticks` |
| A call that fails or times out has no effect on any object | `failed_call_has_no_effect`, `timeout_has_no_effect` |
| A lock that succeeds gives the caller the mutex, until it unlocks | `lock_outcome`, `lock_wait_outcome`, `mutual_exclusion` |
| Messages leave a queue in the order they entered; none is lost or duplicated | `messages_are_conserved` |
| No semaphore unit is lost or made up | `units_are_conserved` |
| The result of a call does not change before the task sees it | `result_is_stable` |
| An interrupt handler's event does not disturb the interrupted task | `interrupt_is_transparent` |
| No task waits for something that is available | `no_lost_wakeup` |
| While a mutex holder is ready, nothing less urgent than any of its waiters runs | `no_priority_inversion` |
| A boost ends with its cause | `no_stale_boost` |
| An event has exactly one outcome | `next_is_deterministic` |

Three of these are about whole executions of any length: `sleep_lasts_n_ticks`,
`wait_lasts_at_most_n_ticks` and `mutual_exclusion`. The others are about one state
or step. A task that waits for room enters its message when it stops waiting, so
waiting senders go by priority and not by the time of their call.

The method is refinement of an abstract state machine, with an inductive invariant.
Inside the kernel nothing runs concurrently, so no separation logic is needed. It
would be for more cores, or to verify the trap handlers and stacks.

`scripts/mutants.py` plants bugs in the kernel, one at a time, and checks that
the proofs reject each one. Some weaken the specification instead: since an event
has exactly one outcome, a clause that goes missing is noticed. The practice of
checking specifications this hard, and several of the theorems, were prompted by
the [verification of xv6](https://arxiv.org/abs/2609.04043). [TRUSTED.md](TRUSTED.md) lists what the proofs do not cover.
