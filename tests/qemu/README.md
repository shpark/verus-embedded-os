# QEMU Test Harness

`scripts/qemu-test.py` runs firmware images via `scripts/run-qemu.sh` and
validates guest exit codes, timeouts, forbidden markers (e.g. `PANIC:`), and
ordered serial trace patterns.

## Usage

```bash
# Verify the harness itself (negative and positive tests without QEMU):
scripts/qemu-test.py --self-test

# List defined scenarios:
scripts/qemu-test.py --list

# Run default enabled scenarios against the built debug firmware:
scripts/qemu-test.py

# Run a specific scenario or ELF with a custom timeout:
scripts/qemu-test.py --scenario m1-preempt --elf path/to/firmware --timeout 15
```

## M1 serial markers

To keep the QEMU assertions decoupled from exact log formatting, M1 scenarios
look for concise markers on UART:

- `m1-preempt`:
  1. `verus-kernel: boot ok`
  2. `task:low start`
  3. `task:high run` (timer tick preempts low-priority task)
  4. `task:low resume` (low-priority task resumes after high-priority yields/sleeps/finishes)
  5. `m1: pass`, followed by QEMU finisher exit `0`

- `m1-sleep-wake`:
  1. `verus-kernel: boot ok`
  2. `task:high sleep`
  3. `task:low run`
  4. `task:high wake`
  5. `m1: pass`, followed by QEMU finisher exit `0`

## Input

A scenario can hold a `dialogue`: a list of `[pattern, text]`. Each text is sent to
the guest's console once the output since the previous text matches the pattern.

`scripts/check.sh` runs every default scenario on each supported target.

## On a board

`scripts/run-board.py` loads an image into the RAM of a board and leaves its flash alone.
It can take the place of QEMU, one scenario at a time. For the ESP32-C6, it needs a Python that has `esptool`:

```bash
cargo build -p firmware --features esp32c6 --target riscv32imac-unknown-none-elf --target-dir target/esp32c6
BOARD=esp32c6 python scripts/qemu-test.py --runner scripts/run-board.py --jobs 1 \
    --elf-dir target/esp32c6/riscv32imac-unknown-none-elf/debug
```

For the Pico 2, it needs `picotool`. Hold BOOTSEL while you plug the board in. After each
run the board goes back there by itself, unless the kernel hangs. The console is on the
same USB cable:

```bash
cargo build -p firmware --features pico2-usb --target thumbv8m.main-none-eabi --target-dir target/pico2-usb
BOARD=pico2 scripts/qemu-test.py --runner scripts/run-board.py --jobs 1 \
    --elf-dir target/pico2-usb/thumbv8m.main-none-eabi/debug
```

The target `riscv32imac-unknown-none-elf` runs on the RISC-V cores of the same chip. Add
`--scenario isolation-pico2` for the attacks that only this chip has.
