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
scripts/qemu-test.py --scenario preempt --elf path/to/firmware --timeout 15
```

## Serial markers of `preemption`

To keep the QEMU assertions decoupled from exact log formatting, these scenarios
look for concise markers on UART:

- `preempt`:
  1. `verus-kernel: boot ok`
  2. `task:low start`
  3. `task:high run` (timer tick preempts low-priority task)
  4. `task:low resume` (low-priority task resumes after high-priority yields/sleeps/finishes)
  5. `preemption: pass`, followed by QEMU finisher exit `0`

- `sleep-wake`:
  1. `verus-kernel: boot ok`
  2. `task:high sleep`
  3. `task:low run`
  4. `task:high wake`
  5. `preemption: pass`, followed by QEMU finisher exit `0`

## Input

A scenario can hold a `dialogue`: a list of `[pattern, text]`. Each text is sent to
the guest's console once the output since the previous text matches the pattern.

`scripts/check.sh` runs every default scenario on each supported target.

`scripts/firmware-mutants.py` gives each scenario only 4 seconds. One that should end by itself
must be faster than that, or it fails there without any planted bug, and every bug seems caught.

## Boot firmware

Run `scripts/install-boot-firmware.sh` once to get OpenSBI, U-Boot and TF-A in pinned versions.
OpenSBI starts the RV64 kernel for S-mode, which has the feature `qemu_virt_sbi`.

`QEMU_BOOT` makes `scripts/run-qemu.sh` start a kernel from a Linux Image, in the way of a real
machine: `u-boot` on arm64 and on RV64 in S-mode, and on arm64 also `tf-a`, which starts U-Boot,
and `image`, for which QEMU is enough. arm64 kernels start at EL2, with 4 cores, also without
`QEMU_BOOT`. `QEMU_BOOT=el1` starts one at EL1, on one core. Firmware needs a
longer timeout:

```bash
QEMU_BOOT=tf-a scripts/qemu-test.py --timeout 20 --elf-dir target/aarch64-unknown-none-softfloat/debug
```

`scripts/check.sh` runs all of these. It skips those whose firmware is missing, and says so.

## Samples

In QEMU, on any of the four targets `riscv32imac-unknown-none-elf`, `riscv64imac-unknown-none-elf`,
`aarch64-unknown-none-softfloat` and `thumbv8m.main-none-eabi`:

```bash
cargo run -p firmware --bin beacon --target riscv32imac-unknown-none-elf
cargo run -p firmware --bin philosophers --target riscv32imac-unknown-none-elf
```

`console` needs a keyboard, and more than the usual ten seconds. Type `help` for its commands
and `quit` to end it:

```bash
cargo build -p firmware --bin console --target riscv32imac-unknown-none-elf
QEMU_STDIN=1 QEMU_TIMEOUT=600 scripts/run-qemu.sh target/riscv32imac-unknown-none-elf/debug/console
```

On a board, build as shown in the next section. Then, for the Pico 2 or the ESP32-C6:

```bash
QEMU_STDIN=1 QEMU_TIMEOUT=600 scripts/run-board.py pico2 target/pico2-usb/thumbv8m.main-none-eabi/debug/console
QEMU_STDIN=1 QEMU_TIMEOUT=600 python scripts/run-board.py esp32c6 \
    target/esp32c6/riscv32imac-unknown-none-elf/debug/console
```

The same goes for `beacon` and `philosophers`, which need no `QEMU_STDIN`. A line that you type
is sent when you press Enter, and shows twice: the shell echoes it too. The scenarios of these
three passed from RAM, in debug builds, on the ESP32-C6 and on both kinds of core of the Pico 2.
For `blinky`, see [Blinky](#blinky).

In QEMU there is no LED to see. To check that it blinks, type `blink 100` and then `uptime` twice.

## Several cores

`smp.json` holds the scenarios that need 4 cores. `scripts/check.sh` runs it on the three
`virt` machines, and on arm64 also with each boot firmware. The images also build for boards with one core, but stop there at boot.

```bash
scripts/qemu-test.py --suite tests/qemu/smp.json --elf-dir target/riscv64imac-unknown-none-elf/debug
```

- `smp`: all cores meet, then check their own ticks, semaphores and registers at the same time.
  Each prints one line, in turn, before `smp: pass`.
- `smp-isolation`: tasks on core 2 access the stacks of a task on core 1 and of one on their own core.
  Each is stopped with a `FAULT` line, and the other tasks go on. Such lines name the core, unless it is core 0.
- `smp-panic`: the kernel of core 0 panics while the other cores print. The message comes out whole, and last.
- `smp-panic-secondary`: the same for the kernel of core 2, whose application is wrong.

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

### Latency

How long from the alarm of a timer to the task that waits for it; [results](../../docs/ROADMAP.md#1-latency).
It needs the feature `clock`, here with a release build on the Arm cores of the Pico 2:

```bash
cargo build --release -p firmware --features pico2-usb,clock --bin latency \
    --target thumbv8m.main-none-eabi --target-dir target/latency-pico2
QEMU_TIMEOUT=20 scripts/run-board.py pico2 target/latency-pico2/thumbv8m.main-none-eabi/release/latency
```

### Blinky

`blinky` blinks the LED of the board forever, and prints a line for each change. From RAM,
which leaves flash alone, for as many seconds as `QEMU_TIMEOUT` says:

```bash
QEMU_TIMEOUT=60 scripts/run-board.py pico2 target/pico2-usb/thumbv8m.main-none-eabi/debug/blinky
```

It then goes on without a reader, until the next `run-board.py` stops it or the power goes.
For the ESP32-C6, name that board and its image.

The test suite leaves it out unless you add `--scenario blinky`. It never ends, so the test
watches it until a line comes 5 seconds or more after the first one, and then stops the
runner. The lines must alternate, without a long gap, and there must not be too many. Afterwards a Pico 2 does not go back to BOOTSEL by itself.

From flash, the board also starts it whenever it gets power. **This replaces the program in
flash**, so save all of flash first. On a Pico 2 (not the W, whose LED is on the radio chip)
in BOOTSEL (tried on the Arm cores):

```bash
picotool save -a before.uf2
cargo build -p firmware --features pico2-flash --target thumbv8m.main-none-eabi --target-dir target/pico2-flash
picotool load -v -x target/pico2-flash/thumbv8m.main-none-eabi/debug/blinky -t elf
```

The text goes to UART0 here: GPIO0, 115200 baud. To go back, hold BOOTSEL while you plug the
board in, then `picotool load -v -x before.uf2`.

On an ESP32-C6, the ROM can start the image from the beginning of flash, without a boot
loader. That works on revision v0.1 of the chip; saving and going back have not been tried. The
LED is that of the ESP32-C6-DevKitC-1, which has 8 MB of flash. `$PORT` is the serial port of the
board. Do not go on if the first command says that secure boot or flash encryption is on:

```bash
python -m esptool --chip esp32c6 -p $PORT get_security_info
python -m esptool --chip esp32c6 -p $PORT -b 921600 read_flash 0 ALL before.bin
python -m esptool --chip esp32c6 -p $PORT -b 921600 verify_flash 0 before.bin
cargo build -p firmware --features esp32c6 --target riscv32imac-unknown-none-elf --target-dir target/esp32c6
python -m esptool --chip esp32c6 elf2image --flash_mode dio --flash_freq 40m --flash_size 8MB \
    -o target/esp32c6/blinky.bin target/esp32c6/riscv32imac-unknown-none-elf/debug/blinky
python -m esptool --chip esp32c6 -p $PORT -b 921600 write_flash 0 target/esp32c6/blinky.bin
```

This overwrites the boot loader and the partition table of the program that was there. To go
back, use `write_flash 0 before.bin`. Keep that file to yourself: it can hold Wi-Fi passwords.

## On Wokwi

[Wokwi](https://wokwi.com) simulates the ESP32-C6 in a browser. **It does not enforce the PMP, so
tasks are not isolated there.** Use it to see scheduling, timers and serial input, not to test
protection or the LED.

By hand, without an account: build as below, and make an image of the ELF file with `elf2image`, as for flash
in [Blinky](#blinky). Open <https://wokwi.com/projects/new/esp32-c6>, replace the text of
`diagram.json` with `scripts/wokwi-diagram.json`, press F1 in the editor, choose
"Upload Firmware and Start Simulation...", and pick the `.bin` file. The ELF file itself does not start.

`scripts/run-wokwi.mjs` does the same in a headless browser, and can take the place of QEMU. It
needs Node, `playwright` with its Chromium, and a Python that has `esptool`; set `PLAYWRIGHT` and `PYTHON`
if they are elsewhere. The image goes to a public site, so the build leaves your home directory out of it:

```bash
RUSTFLAGS="--remap-path-prefix=$HOME=/home" cargo build -p firmware --locked --features esp32c6 \
    --target riscv32imac-unknown-none-elf --target-dir target/wokwi
QEMU_TIMEOUT=20 scripts/run-wokwi.mjs target/wokwi/riscv32imac-unknown-none-elf/debug/blinky
scripts/qemu-test.py --runner scripts/run-wokwi.mjs --jobs 1 --timeout 60 \
    --elf-dir target/wokwi/riscv32imac-unknown-none-elf/debug --scenario blinky --scenario boot
```

`blinky` never ends, so the first of these runs ends with status 124. If the test suite
has to kill the runner, as it always does with `blinky`, directories named `playwright*` stay in `$TMPDIR`.

Wokwi is free only for personal, non-commercial use. Its terms also forbid automated systems that collect
content from the service or may disrupt it. Read them before you use the script, keep the runs few, and do
not put them in CI.

Seen in December 2026, with an unchanged kernel:

- Pass: `boot`, `preempt`, `sleep-wake`, `context-switch`, `blinky`, `ipc`, `mutex`, `stress`, `timeout`,
  `interrupt`, `bad-stack`, `shared-stack`, `non-secure`, `philosophers`, `console-overrun`, `pin`.
  Of these, `bad-stack` and `shared-stack` say nothing about protection here, and `blinky` is confirmed
  only by its text.
- The LED does not blink: in `blinky` it turns white and stays so. The cause is not known.
- Fail: `isolation-a`, `isolation-b`, `isolation-c`, `overflow`, `two-faults`, `beacon`, `console`. Each needs
  the PMP to stop a task. Its registers can be written and read back, so the check at the start of the kernel
  passes, but no access is ever refused. The same scenarios pass in QEMU.
- Tasks do run in U-mode: `wfi` and access to `mstatus` stop them.
- `ebreak` does nothing, which `isolation-c` also notices. Unmapped addresses can be read and written without a trap.
- The reset that follows a panic of the kernel does nothing, so the message is the last output. The
  run ends by timeout.
- The CPU runs about 8 million instructions per second. `latency` passes only in a release build, and its
  times say nothing about the chip.
