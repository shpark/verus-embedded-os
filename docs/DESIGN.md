# Design

Each core has a kernel and a fixed set of tasks of its own, and shares no kernel object with
another core. What follows is about one core. The most urgent ready task runs, and tasks
of equal priority take turns at each tick. Tasks synchronise through semaphores,
mutexes and message queues. Everything is allocated statically.

![Layers of the kernel](figures/layers.svg)

Only the grey part is verified. It has no `unsafe` code and never touches hardware. It also
supplies the instructions that save and restore a task, and the memory regions of each task.

## Kernel entries

A timer tick, a device interrupt or a system call enters the kernel. The architecture layer saves the
context of the running task, `Dispatcher` updates the kernel state and picks a
task, and the architecture layer restores that task's context. So does a fault of a task.

![A tick preempts a task](figures/preemption.svg)

Interrupts stay masked while the kernel runs, so each entry is one indivisible
step of the verified state machine. Grey: running. Empty box: ready. Illustrative times.

![Saved context of a task](figures/frames.svg)

Each task has a save area in kernel memory. No port trusts the task's stack pointer.
Grey: written by the hardware, with the rights of the task, on the task's own stack. The
kernel stops a task whose stack pointer is elsewhere, where others could change this part.

The programs that save and restore a context are lists of instructions in
`context.rs`. Verus checks them against a small model of the machine: a task goes on
with exactly the registers it had, whatever ran in between, except for those whose
saved values the kernel replaced, such as the result of a call. Saving writes nothing
but the save area, which is apart from all others and out of reach of tasks. The firmware
encodes these same lists into its trap handlers.

## Isolation

Tasks run unprivileged, and the memory protection of the CPU limits them: PMP on
RISC-V, page tables on arm64, the MPU on Armv8-M.

![What a task can access](figures/memory.svg)

`Layout::regions` decides what a task gets, and is proven to give no access to the
kernel's memory or to another task's stack. The layout comes from the linker, and is
checked at boot. Every region is a power of two in size and starts at a multiple of it,
since the PMP of some chips can express nothing else. `protect.rs` computes the words for the
PMP and MPU registers, and is proven to give a task exactly these regions. On arm64,
`paging.rs` does the same for every entry of the page tables and the registers that govern
them, also after a change of stacks. Tasks reach the kernel, the console, the LED and the clock only by system call.
They share the variables of the application, so isolation is
between a task and the kernel, and between stacks, not between the data of two tasks.

A task that breaks the rules, panics, or makes an unknown system call is reported and
stopped for good. No other task and no kernel object changes. A mutex that it held
stays locked, since the data behind it may be inconsistent; use a time limit where
that matters. A fault inside the kernel or an interrupt handler stops the system.

On a board that runs the program from flash, such a crash starts it again. After three restarts
in a row, a fourth crash within a minute of the start ends that: the Pico 2 waits for a PC in
BOOTSEL, and the ESP32-C6 stands still until a reset. A minute without a crash clears the
count, and so does a loss of power. A task that calls `shutdown` causes no restart.

## Task states

![States of a task](figures/task-states.svg)

- `sleep(n)` ends on exactly the `n`th tick. The first tick may come at any
  moment, so the delay lies between `n - 1` and `n` periods.
- A task blocks when it asks for something unavailable: a unit of an empty
  semaphore, a held mutex, room in a full queue, or a message from an empty one.
- A task that ends or is stopped never runs again.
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

[PROOFS.md](PROOFS.md) introduces the proofs to readers new to Verus. This is the summary.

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
| A lock that succeeds gives the caller the mutex, until it unlocks | `lock_success_means_ownership`, `lock_success_after_wait_means_ownership`, `mutual_exclusion` |
| Messages leave a queue in the order they entered; none is lost or duplicated | `messages_are_conserved` |
| No semaphore unit is lost or made up | `units_are_conserved` |
| The result of a call does not change before the task sees it | `result_is_stable` |
| An interrupt handler's event does not disturb the interrupted task | `interrupt_is_transparent` |
| A saved context is restored exactly, and saving touches nothing else | `context::riscv_context_survives`, `arm64_context_survives`, `v8m_context_survives` |
| Save areas are aligned, in the kernel's memory, and apart from each other | `memory::save_areas_are_apart` |
| A task cannot access the kernel's memory or another stack, nor execute what any task can write | `memory::tasks_are_isolated` |
| The PMP and MPU words of a task give it no access to the kernel's memory or another stack | `protect::pmp_isolates`, `mpu_isolates` |
| The arm64 page tables of a task give it no access there either, also after a change of stacks | `paging::tables_isolate`, `swapping_stacks_is_enough` |
| Each call gets its result exactly once | `Dispatcher::call`, `resume` |
| A stopped task never runs again, and its stop changes nothing else | `stopped_for_good`, `stop_is_contained` |
| No task waits for something that is available | `no_lost_wakeup` |
| While a mutex holder is ready, nothing less urgent than any of its waiters runs | `no_priority_inversion` |
| A boost ends with its cause | `no_stale_boost` |
| An event has exactly one outcome | `next_is_deterministic` |

Three of these are about whole executions of any length: `sleep_lasts_n_ticks`,
`wait_lasts_at_most_n_ticks` and `mutual_exclusion`. The others are about one state
or step. A task that waits for room enters its message when it stops waiting, so
waiting senders go by priority and not by the time of their call.

The method is refinement of an abstract state machine, with an inductive invariant.
Inside the kernel nothing runs concurrently, so no separation logic is needed. The
proof about contexts uses its central idea by hand: it names the memory that a program
writes, and all else is unchanged. Several cores each run a kernel of their own, so this
still holds for each; kernel objects shared between cores would need the real thing.

`scripts/mutants.py` plants bugs in the kernel, one at a time, and checks that
the proofs reject each one. Some weaken the specification instead: since an event
has exactly one outcome, a clause that goes missing is noticed.
`scripts/firmware-mutants.py` does the same to the unverified firmware, where the QEMU
tests must notice. The practice of
checking specifications this hard, and several of the theorems, were prompted by
the [verification of xv6](https://arxiv.org/abs/2609.04043). [TRUSTED.md](TRUSTED.md) lists what the proofs do not cover.
