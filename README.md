# verus-kernel

A small preemptive, fixed-priority RTOS kernel for RV32IMAC (QEMU `virt`, one
hart, M-mode), with its core verified in [Verus](https://github.com/verus-lang/verus).

    scripts/install-verus.sh   # pinned Verus and Rust toolchain
    scripts/check.sh           # verify, build, boot in QEMU; run before merging

- `crates/kernel-core`: verified, `no_std`, no `unsafe`, no hardware access
- `crates/firmware`: trusted boot and hardware layer
- `docs/INTERFACES.md`: ownership, interfaces, workflow
- `docs/TRUSTED.md`: what the proofs do not cover

Status: skeleton. It boots, prints and exits; there is no scheduler or trap handling yet.
