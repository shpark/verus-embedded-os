# Experiments

Not part of the kernel, and not run by `scripts/check.sh`. They belong to
[Verifying the hardware-facing layer](../research/hardware-interfaces.md). None of them writes flash.

| Experiment | Question | State |
|---|---|---|
| `uart-rx/uart_rx.rs` | Can a receive path be proven against a UART that runs by itself? | yes: 6 verified, 0 errors |
| `uart-rx/mutants.py` | Does the proof reject planted bugs? | yes: 6 of 6 |
| `pmp-rtl/` | Does our PMP rule describe the RP2350's logic? | loads, stores, 32-bit fetches: yes. 16-bit fetches at an edge: no |
| `uart-rx/esp32c6/` | Is the UART model true for the ESP32-C6? Which registers enable interrupts? How do fetches behave at an edge? | run, see `result.txt`. The model was wrong about overflow, now corrected. The software interrupt arrived through PLIC_MX, not INTPRI. Fetches follow our rule |
| `uart-rx/pico2/` | Is the UART model true for the RP2350? | run, see `result.txt`. Yes with the FIFO off. There, a receive interrupt cleared while a byte waits does not come back |
| `pmp-rtl/pico2/` | Does the chip behave as its RTL at an edge? | run, see `result.txt`. Yes, so our rule is wrong there |

## Without a board

    . scripts/env.sh
    verus --crate-type=lib docs/experimental/uart-rx/uart_rx.rs
    python3 docs/experimental/uart-rx/mutants.py
    docs/experimental/pmp-rtl/run.sh           # needs git and verilator

Trusted in `uart_rx.rs`: `Device::runs_to`, `taken_from`, the token `Uart` and the three register accesses.

## ESP32-C6

    cd docs/experimental/uart-rx/esp32c6
    rustc --edition 2021 --target riscv32imac-unknown-none-elf -C panic=abort -O -C link-arg=-Tprobe.ld probe.rs
    # then load `probe` into RAM, for example with esptool

UART1 is looped back inside the chip, so no wire is needed. UART0 reports at 115200 baud.

## Pico 2

    cd docs/experimental/uart-rx/pico2         # or pmp-rtl/pico2, with the RISC-V toolchain
    cmake -G Ninja -B build . && ninja -C build    # needs PICO_SDK_PATH
    picotool load -x build/probe.elf           # or build/edges.elf; after starting with BOOTSEL held

The program runs from RAM and reports over USB as soon as a terminal opens the port. Afterwards the
chip waits in BOOTSEL. Plug it in again to start the program in flash.
