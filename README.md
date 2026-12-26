# verus-kernel

A small preemptive RTOS kernel in Rust whose core is verified with
[Verus](https://github.com/verus-lang/verus). It runs on RV32, RV64, arm64 and
Armv8-M in QEMU, and on the ESP32-C6 and the Raspberry Pi Pico 2, on one core.

- Fixed-priority scheduling, round-robin within a priority
- Sleep, counting semaphores, message queues, and mutexes with priority inheritance
- Time limits on every blocking call
- Interrupt handlers that wake tasks through semaphores and queues
- Tasks run unprivileged behind PMP, MPU or page tables; a fault stops only the task that caused it
- No heap: tasks and kernel objects are static

![Layers of the kernel](docs/figures/layers.svg)

Only the grey part is verified: scheduling, blocking, time limits, hand-over and
priority inheritance follow a written specification. So do the instructions that save and
restore tasks, the choice of what memory each task may access, and the register values that
enforce it on RISC-V and Armv8-M. Boot, drivers and the rest of the trap handlers are tested,
not proven. This is a
research project and not ready for products.

![Terminal recording: on the Pico 2, blinky prints on and off in turn, every half second](docs/figures/blinky.gif)

[blinky](crates/firmware/src/bin/blinky.rs) on a real Pico 2 ([asciicast](docs/figures/blinky.cast)).
It switches the LED of the board and prints a line, every half second, forever; the recording
stops after ten seconds. To run it, see [Blinky](tests/qemu/README.md#blinky).

![Terminal recording: on the Pico 2, five tasks that access memory of the kernel or of another task are each stopped with a FAULT line, and isolation passes; then the mutex program passes](docs/figures/pico2.gif)

Two tests on the same board ([asciicast](docs/figures/pico2.cast)); unlike an application, a
test shuts the kernel down when it is done. On the Arm cores, five tasks try to reach memory
that is not theirs, and each is stopped. On the RISC-V cores of the same chip, a task gets a
mutex through a chain of two, before a task of middle priority runs.
To repeat them, see [On a board](tests/qemu/README.md#on-a-board).

## Use

    scripts/install-verus.sh     # pinned Verus and Rust toolchain (x86-64 Linux)
    scripts/check.sh             # verify, build, and run all tests in QEMU
    . scripts/env.sh             # in fish: source scripts/env.fish
    scripts/mutants.py           # check that the proofs reject planted bugs
    scripts/firmware-mutants.py  # and that the tests do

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

Blocking calls also come with a limit, such as `EVENTS.receive_within(100)`, or
without waiting, such as `EVENTS.try_receive()`. An interrupt handler passes on
what a device delivers:

```rust
firmware::app!(
    tasks: [(2, reader)],
    interrupts: [(uart::RX_IRQ, received)],
    setup: uart::listen, // tasks cannot reach devices
);

fn received(interrupt: &mut Interrupt) {
    while let Some(byte) = uart::read() {
        let _ = interrupt.send(&EVENTS, byte as usize); // refused if the queue is full
    }
}
```

## Samples

- [blinky](crates/firmware/src/bin/blinky.rs): blinks the LED, forever
- [console](crates/firmware/src/bin/console.rs): a small shell with input by interrupt. Its
  `crash` command breaks a task, and the shell and the LED go on
- [philosophers](crates/firmware/src/bin/philosophers.rs): five tasks share five mutexes, and
  the order of locking keeps them from waiting forever
- [beacon](crates/firmware/src/bin/beacon.rs): flashes Morse code. When the transmitter
  crashes, a monitor notices the silence and starts a spare

All four have run in QEMU, on the Pico 2 and on the ESP32-C6. See
[Samples](tests/qemu/README.md#samples) for how to run them. The other programs in
`crates/firmware/src/bin` are tests.

![Terminal recording: on the Pico 2, the console sample makes three tasks crash, one after the other, and answers every time that it is still here](docs/figures/console.gif)

`console` on a real Pico 2 ([asciicast](docs/figures/console.cast)); a script typed the commands.

## Documentation

- [docs/DESIGN.md](docs/DESIGN.md): how it works and what is proven
- [docs/PROOFS.md](docs/PROOFS.md): introduction to the proofs, theorem by theorem
- [docs/TRUSTED.md](docs/TRUSTED.md): what the proofs do not cover
- [docs/INTERFACES.md](docs/INTERFACES.md): layers, targets and workflow
- [docs/ROADMAP.md](docs/ROADMAP.md): which hardware to use next

## Licence

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your option. Contributions
are under the same terms.
