# What is proven: an introduction

This is a guided tour of the proofs in `crates/kernel-core`, for readers who know Rust but
not Verus. [DESIGN.md](DESIGN.md) explains how the kernel works, and [TRUSTED.md](TRUSTED.md)
lists everything that the proofs take for granted. In doubt, the source decides.

In one sentence: **every kernel step does exactly what a short specification says, and that
specification has the properties we want from an RTOS.** Beside this main result there are
three smaller ones, about saving tasks, about which memory a task gets, and about the
registers that enforce it.

## Reading Verus

Verus checks Rust code against annotations when it compiles. Nothing is checked at run time,
and the annotations leave no trace in the binary. There are three kinds of functions:

| Kind | Runs? | Purpose |
|---|---|---|
| `fn` | yes | Ordinary code. Verus proves that it meets its contract |
| `spec fn` | no | A mathematical definition: what we mean by "ready" or "next state" |
| `proof fn` | no | A theorem or lemma: given `requires`, then `ensures`. The body is the proof |

- `requires` is what a caller must establish, and `ensures` what it gets in return.
- An `invariant` holds in every round of a loop. `decreases` shows that the loop ends.
- `old(self)` and `final(self)` are the state before and after a `&mut self` method.
- `int`, `Seq` and `Map` are mathematical: unbounded, and only for specifications.
- `view()` maps a data structure to the mathematical value that it stands for.

To follow the claims, read the `requires` and `ensures`. Proof bodies can be skipped, since
Verus checks them. The definitions that the claims use cannot.

For all verified code, Verus also proves without being asked that arithmetic does not
overflow, that no index is out of bounds, and that loops and recursion end.

## The main result

![What the proof says](figures/refinement.svg)

**1. The specification.** [`spec.rs`](../crates/kernel-core/src/spec.rs) describes the kernel
as a state machine. `State` holds what the kernel knows: priorities, sleeping and blocked
tasks, the ready queue, semaphores, mutex owners, messages. `next(pre, event, post)` says
whether `post` may follow `pre` on an event. It has two parts:

- `effect`: what the event itself does, such as `lock`, `send` or `tick`.
- `reschedule`: priorities are then exactly what inheritance demands, and the first ready task of
  the highest priority runs.

**2. The code follows it.** The contract of `Kernel::step` in
[`kernel.rs`](../crates/kernel-core/src/kernel.rs) is the centre of the whole proof:

```rust
pub fn step(&mut self, event: Event) -> (r: TaskId)
    requires
        old(self).dispatched(),
    ensures
        final(self).dispatched(),
        next(old(self).view(), event, final(self).view()),
        r.wf(),
        r.index == final(self).view().current(),
```

From any valid state, on any event, the new state is one that `next` allows, it is valid
again, and the returned task is the one to run. Since validity is kept, it holds after any
number of steps.

**3. The specification is good.** [`theorems.rs`](../crates/kernel-core/src/theorems.rs)
proves properties of `next`, without looking at the code. By step 2 they hold for the code.

### An example

A low task calls `SemGive(3)` while an urgent task waits for semaphore 3.

1. In the specification, `sem_give` uses `signal`: there is a waiter, so `wake_blocked_at` makes it ready
   and gives it the unit. The count stays 0. `reschedule` then selects the urgent task.
2. In the code, `step` calls `sem_give`, which finds the task with `next_waiter` and wakes it.
   Then `update_inherited_priorities` and `dispatch` run. The contracts of these functions add up to `next`.
3. `units_are_conserved` says that the unit was neither lost nor counted twice, and
   `no_lost_wakeup` that nobody is left waiting for a semaphore that has units.

### What a valid state is

The invariant comes in three strengths, each including the one before:

| Predicate | Holds | Says |
|---|---|---|
| `ok` | inside a step | Tables are consistent: the ready queue has exactly the ready tasks, once each. The list of blocked tasks matches what tasks wait for. Tasks wait only for what is unavailable |
| `wf` | between steps | Also: the current task is ready, and priorities are exactly as inherited |
| `dispatched` | while a task runs | Also: the current task is the scheduler's choice |

## The theorems

Those marked **run** speak of whole executions of any length. The others speak of one state
or one step, and so of every state or step that the kernel can reach.

### Scheduling

In `sched.rs`: `chosen_is_ready_and_highest`, `idle_runs_last`. The rest is in `theorems.rs`.

| Theorem | In words |
|---|---|
| `chosen_is_ready_and_highest` | The running task is ready, and no ready task has a higher priority |
| `idle_runs_last` | If the idle task runs, no other task is ready |
| `no_overtaking` | No task gets ahead of one that is ready and waits for its turn. After a tick or a yield, the task that ran is behind it |
| `interrupt_is_transparent` | A `Signal` or `Post` from a handler leaves the interrupted task ready, in its place, with the same result |

### Time

| Theorem | In words |
|---|---|
| `sleep_is_exact` | Each tick shortens a sleep by one, and nothing else does |
| `sleep_lasts_n_ticks` (**run**) | So `Sleep(n)` ends on exactly the `n`th tick |
| `timeout_is_exact` | Each tick shortens a timeout by one. A wait ends early only by an event that can supply what the task waits for |
| `wait_lasts_at_most_n_ticks` (**run**) | So a wait with timeout `n` ends with success before the `n`th tick, or with `TimedOut` on it |

### Semaphores, mutexes and queues

| Theorem | In words |
|---|---|
| `no_lost_wakeup` | No task waits for something that is available |
| `units_are_conserved` | Units before, plus units given, equal units after, plus units taken |
| `messages_are_conserved` | The same for messages, and in order: first in, first out |
| `lock_success_means_ownership`, `lock_success_after_wait_means_ownership` | A lock reports success if and only if it gave the caller the mutex |
| `owner_keeps_mutex` | Only an unlock by its owner takes a mutex away |
| `mutual_exclusion` (**run**) | So a task keeps a mutex until it unlocks it, and critical sections never overlap |
| `failed_call_has_no_effect` | A call that is refused, or fails at once with timeout zero, changes no object |
| `timeout_has_no_effect` | Nor does one that times out |
| `result_is_stable` | The result of a call does not change before the task runs again |

### Priority inheritance

| Theorem | In words |
|---|---|
| `no_priority_inversion` | While the holder of a mutex is ready, what runs is at least as urgent as every waiter. Nothing is said if the holder sleeps or is blocked |
| `no_stale_boost` | A task that nobody waits for has its assigned priority |

### Stopped tasks

| Theorem | In words |
|---|---|
| `stopped_for_good` | A stopped task never becomes ready again |
| `stop_is_contained` | A stop changes no object, and no other task's sleep, wait or result. Mutexes of the task stay locked |

### The specification itself

`next_is_deterministic`: from a given state, an event has exactly one outcome. This guards
against holes in `spec.rs`, since a forgotten clause would usually leave a choice.

## The verified functions

This is the code that runs. All of it is checked against contracts.

| File | Functions | What the contracts say |
|---|---|---|
| [`dispatcher.rs`](../crates/kernel-core/src/dispatcher.rs) | `new`, `interrupt`, `call`, `resume`, `accepts`, `current` | What the firmware calls. Events follow `next`, and each call gets its result exactly once, when its task runs again |
| [`kernel.rs`](../crates/kernel-core/src/kernel.rs) | `new`, `init_semaphore`, `add_task`, `start` | Setting up gives exactly the configured state |
| | `step` | See above |
| | `sem_take`, `sem_give`, `signal`, `lock`, `unlock`, `send`, `post_message`, `receive`, `tick` | Each follows the `spec fn` of the same name |
| | `next_waiter` | Finds the most urgent waiter, and of equals the one that has waited longest |
| | `update_inherited_priorities` | Computes exactly the inherited priorities, through chains of mutexes |
| [`sched.rs`](../crates/kernel-core/src/sched.rs) | `add_task`, `tick`, `yield_current`, `suspend_current`, `unblock`, `set_priority`, `dispatch` | The ready queue and sleeping tasks change exactly as in `sched::State` |
| [`ring.rs`](../crates/kernel-core/src/ring.rs) | `new`, `len`, `push`, `pop` | The ring buffer behaves as a sequence: `push` appends, `pop` takes the first |
| [`types.rs`](../crates/kernel-core/src/types.rs) | `TaskId::new`, `Priority::new` | Accept exactly the values in range |
| [`memory.rs`](../crates/kernel-core/src/memory.rs) | `Layout::check`, `stack`, `regions`, `napot` | See [Isolation](#isolation) |
| [`protect.rs`](../crates/kernel-core/src/protect.rs) | `pmp`, `mpu` | See [Isolation](#isolation) |
| [`paging.rs`](../crates/kernel-core/src/paging.rs) | `level1`, `level2`, `level3`, `page`, `pages`, `covered` | See [Isolation](#isolation) |
| [`context.rs`](../crates/kernel-core/src/context.rs) | `riscv_save_op`, `riscv_restore_op`, and the same for `arm64` and `v8m` | See [Contexts](#contexts) |

Small helpers are left out. They are verified too.

## Contexts

[`context.rs`](../crates/kernel-core/src/context.rs) has the programs that save and restore
tasks, as lists of instructions, and a small model of a machine: registers, system registers
and memory. `step` says what one instruction does, and `run` what a program does.

`riscv_context_survives`, `arm64_context_survives` and `v8m_context_survives` say: save a
task, let anything happen that leaves its save area alone, and restore it. Then it has the
registers that it had. Saving writes only to the save area. On RISC-V and arm64, the kernel
may replace some saved words, such as the result of a call, and the theorem says that exactly
those registers differ. On Armv8-M, it covers only what software saves; the hardware saves
the rest.

`save_areas_are_apart`, in `memory.rs`, adds that each save area is aligned, lies in kernel
memory and overlaps no other. So saving one task cannot damage another.

## Isolation

The argument has three links:

1. `Layout::check` runs at boot. If it returns true, the layout of the linker is `wf`: regions
   have a shape that the hardware can express, and those that must be apart are.
2. `Layout::regions` gives a task the code, the constants, the variables of the application,
   and its own stack. `tasks_are_isolated` says that it then cannot access kernel memory or
   another stack, cannot change code or constants, and cannot execute what any task can
   write. `tasks_have_what_they_need` is the converse: the rights it needs, it has.
3. `pmp` and `mpu` compute the register values, and are proven to allow exactly what the
   regions do. When tasks change on RISC-V, only one register is written;
   `switching_changes_the_stack_only` shows that this is enough.

`pmp_isolates` and `mpu_isolates` join the links into one statement: with the register values
of its regions, a task can do nothing with kernel memory or the stack of another task, as far
as `Pmp::allows` and `mpu_allows` describe the hardware. They rest on
`rights_definitions_agree`: `memory.rs` and `protect.rs` each define what a task may do, and
both definitions agree.

Trusted here are:

- `Pmp::allows` and `mpu_allows`, with the definitions that they use. They say what the
  hardware makes of the registers, and only the manuals and tests can confirm them. One chip is
  known to differ: the RISC-V cores of the RP2350, at the edges of the code region. The linker
  script keeps kernel memory and stacks away from there; see [TRUSTED.md](TRUSTED.md).
- That the firmware writes exactly these values to the registers.
- That nothing else in the registers allows more. On Armv8-M, no other MPU region may be on; the
  firmware turns them off at the start. On RISC-V, the same goes for PMP entries behind ours,
  unless `deny_rest` shuts them out: then our last entry matches every address, and `pmp` is
  proven to leave the others no say. All RISC-V boards here set it. The RP2350 needs it, since
  its RISC-V cores have fixed entries that allow access.

On arm64, page tables take the place of these registers, in
[`paging.rs`](../crates/kernel-core/src/paging.rs):

- `level1`, `level2`, `level3` and `page` compute the entries. `translate` models how the
  hardware walks the three tables, and `tables_allow` what a task can then do.
- `tables_allow_the_regions`: at every address, a task can do exactly what its regions permit, and
  an address leads to the memory at that same address. This includes the devices, which tasks cannot use.
- `swapping_stacks_is_enough`: when tasks change, the tables are right again once the pages of the
  old stack are closed and those of the new one opened.
- `tables_allow_the_kernel`: the kernel can use its whole image and the devices, but it executes
  nothing except code.
- `registers_are_right`: our values of `TCR_EL1` and `SCTLR_EL1` make the hardware walk as modelled.
- `tables_isolate` is the counterpart of `pmp_isolates`: a task can do nothing with an
  address that leads to kernel memory or to the stack of another task.

Trusted are the model of the walk and of the registers, that `mmu.rs` writes these words to the
right places, and its barriers and TLB flushes: no proof says that the hardware forgets old entries.

## The helper lemmas

Functions named `lemma_*` are steps of other proofs, not claims to rely on. The main ones:

| Lemma | Used for |
|---|---|
| `lemma_expired` | What a tick does to every waiting task. Most theorems need it for the case `Tick` |
| `lemma_queue_step` | How one step changes the ready queue, for `no_overtaking` |
| `lemma_effect_unique`, `lemma_inherited_unique`, `lemma_first_highest_unique` | The three parts of `next_is_deterministic` |
| `lemma_chain_in_range`, `lemma_chain_bounds` | Chains from waiter to mutex holder, for inheritance |
| `lemma_headroom`, `lemma_headroom_update` | `update_inherited_priorities` ends, since priorities only rise and have a maximum |
| `lemma_dispatched` | Every state of an execution is valid |
| `lemma_waits` | Only its own call makes a task wait, for the results in `Dispatcher` |
| `lemma_remove`, `lemma_push` | Lists without duplicates stay so |
| `lemma_riscv_save` and its siblings | The machine after the first `n` instructions, by induction |
| `lemma_ones`, `lemma_natural_aligned`, `lemma_stack` | Arithmetic about powers of two and stacks |

## What is not proven

The most important points; [TRUSTED.md](TRUSTED.md) has the full list.

- **The firmware**: boot, drivers, the rest of the trap handlers, and interrupt handlers of
  applications. It must also call the verified code correctly.
- **The models of the hardware**: what an instruction does, and what PMP and
  MPU registers and page tables mean.
- **How long anything takes.** Time is counted in ticks, not in microseconds.
- **Progress.** A task can starve behind more urgent ones, and tasks can deadlock on mutexes.
- **Privacy between tasks.** They share the variables of the application.
- **That the specification says what you want.** This is why it is worth reading.

## Checking it yourself

    . scripts/env.sh
    cargo verus verify -p kernel-core --locked   # the proofs alone
    scripts/check.sh                             # also builds, and tests in QEMU
    scripts/mutants.py                           # plants bugs that the proofs must reject

A result of `0 errors` for `kernel-core` means that all of the above was proven. The crate
contains no `assume`, `admit` or `external_body`, which would skip a proof; `check.sh`
makes sure of that.

To read the source, start with `next` and `effect` in `spec.rs`, then the statements in
`theorems.rs`, then the contract of `Kernel::step`.
