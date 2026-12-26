# verus-kernel

A small preemptive, fixed-priority RTOS kernel for RV32 and RV64 (QEMU `virt`,
one core), with arm64 and Armv8-M planned. Its core is verified in [Verus](https://github.com/verus-lang/verus).

    scripts/install-verus.sh   # pinned Verus and Rust toolchain
    scripts/check.sh           # verify, build, boot in QEMU; run before merging

- `crates/kernel-core`: verified, `no_std`, no `unsafe`, no hardware access
- `crates/firmware`: trusted boot and hardware layer
- `docs/INTERFACES.md`: ownership, interfaces, workflow
- `docs/TRUSTED.md`: what the proofs do not cover

Status: the verified scheduler, timer preemption, yield and sleep work. IPC,
mutexes and task isolation do not exist yet.
