# Trusted computing base

The proofs assume these are correct:

- Verus, its bundled Z3, `vstd`, and rustc
- All of `crates/firmware`: it is not verified, and it must meet the
  preconditions of the `kernel-core` functions it calls
- The hardware (QEMU `virt`) and the linker script

`kernel-core` contains no `assume`, `admit` or `external_body`. `scripts/check.sh`
rejects these with a text search, which is a guard and not a proof.
