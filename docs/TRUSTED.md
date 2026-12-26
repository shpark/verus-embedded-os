# Trusted computing base

The proofs assume these are correct:

- Verus, its bundled Z3, `vstd`, and rustc
- All of `crates/firmware`: it is not verified, and it must meet the
  preconditions of the `kernel-core` functions it calls. In particular
  `Kernel::dispatched` must hold at each `step`; it does if the kernel is only changed
  through its own methods and no two kernel entries overlap
- The specification itself: `sched::next` must say what we want
- The hardware (QEMU `virt`) and the linker script

`kernel-core` contains no `assume`, `admit` or `external_body`. `scripts/check.sh`
rejects these with a text search, which is a guard and not a proof.

Not covered: stack overflow, timing, and isolation between tasks (all tasks run
privileged and can corrupt the kernel).
