# verus-kernel

A small preemptive RTOS kernel in Rust whose core is verified with
[Verus](https://github.com/verus-lang/verus). It runs on RV32, RV64, arm64 and
Armv8-M, in QEMU, on one core.

- Fixed-priority scheduling, round-robin within a priority
- Sleep, counting semaphores, message queues, and mutexes with priority inheritance
- No heap: tasks and kernel objects are static

![Layers of the kernel](docs/figures/layers.svg)

Only the grey part is verified: scheduling, blocking, hand-over and priority
inheritance follow a written specification. Boot, traps and context switches are
tested, not proven. All tasks run privileged, without isolation. This is a research
project and not ready for products.

## Use

    scripts/install-verus.sh     # pinned Verus and Rust toolchain (x86-64 Linux)
    scripts/check.sh             # verify, build, and run all tests in QEMU
    . scripts/env.sh && scripts/mutants.py   # check that the proofs reject planted bugs

    cargo run -p firmware --bin mutex --target thumbv8m.main-none-eabi

An application lists its tasks as (priority, entry point):

```rust
static EVENTS: Queue = Queue::new(0);

firmware::app!(tasks: [(2, reader), (1, writer)]);

extern "C" fn reader() -> ! {
    loop {
        println!("got {}", EVENTS.receive().unwrap());
    }
}
```

The programs in `crates/firmware/src/bin` are complete examples.

## Documentation

- [docs/DESIGN.md](docs/DESIGN.md): how it works and what is proven
- [docs/TRUSTED.md](docs/TRUSTED.md): what the proofs do not cover
- [docs/INTERFACES.md](docs/INTERFACES.md): layers, targets and workflow
