# Roadmap

Which hardware of the ESP32-C6 and the Pico 2 to use next, and why. Step 1 is done in part, step 5 only in QEMU, the others are not started.
What to verify next is a separate question, answered in the
[plan for the hardware-facing layer](research/hardware-interfaces.md#plan).

Marks: **[C6 n]** and **[RP n]** read in section n of the manual, not tried on a chip.
**[M]** measured on our boards. **[?]** not checked. The manuals are the
[ESP32-C6 TRM](https://www.espressif.com/sites/default/files/documentation/esp32-c6_technical_reference_manual_en.pdf),
version 1.2, and the [RP2350 datasheet](https://datasheets.raspberrypi.com/rp2350/rp2350-datasheet.pdf),
built on 2026-11-19.

| | Step | Question that it answers | Size |
|---|---|---|---|
| 1 | Latency, by a second timer and then a pin | How long from an event to the task that waits for it? | small; the timer is done |
| 2 | DMA, as an experiment | Does DMA reach memory that the PMP or MPU denies to tasks? | medium |
| 3 | Watchdog | Can a board recover from a hang by itself? | small |
| 4 | SPI, looped back | How does a task ask a driver for something? | medium, needs a decision |
| 5 | Second core | What does the kernel need for more than one core? | large, a new model |

## 1. Latency

**Done, for the alarm of a timer:** `src/bin/latency.rs`. The hardware knows when the alarm was due, so no
software comes before the event. Its handler wakes the most urgent task. [M] Release builds, in
microseconds, average / maximum:

| | ESP32-C6, 40 MHz | Pico 2, Arm, 150 MHz | Pico 2, RISC-V, 150 MHz |
|---|---|---|---|
| Quiet: event to task | 24.1 / 38.0 | 5.9 / 10.5 | 5.2 / 9.7 |
| of it: event to handler | 4.1 / 17.7 | 1.0 / 4.8 | 0.8 / 4.8 |
| of it: handler to task | 20.0 / 34.0 | 4.9 / 9.5 | 4.4 / 8.9 |
| Load: event to task | 32.1 / 58.3 | 7.6 / 14.5 | 7.1 / 14.4 |
| of it: event to handler | 11.9 / 38.3 | 2.7 / 9.5 | 2.6 / 5.8 |
| of it: handler to task | 20.3 / 35.9 | 4.9 / 9.9 | 4.5 / 9.4 |
| Load: two readings of the clock in a row | 6.4 / 22.5 | 1.4 / 6.4 | 1.4 / 6.4 |
| Load, debug build: event to task | 166 / 261 | 42.0 / 80.9 | 34.4 / 68.6 |

- The worst of three runs, each with 3000 alarms at other random times. The two parts need not have their maximum in
  the same round.
- Quiet: all other tasks are blocked, but the tick of the kernel still comes every millisecond.
- Load: three less urgent tasks that make system calls without end. It delays the handler, since an
  interrupt waits for the kernel entry before it. The way from the handler to the task hardly changes.
- The task reads the clock by a system call, whose time is part of the results. Nothing is subtracted.
- The clock is the timer itself. It counts at 20 MHz on the ESP32-C6, and at 150 MHz on the Pico 2.
- The speed of the CPU: measured on the ESP32-C6, where our images leave what the ROM sets. It can run at
  160 MHz [?]. On the Pico 2, 150 MHz is what the kernel configures, not a measurement.
- These are measurements, not bounds: still nothing is proven about timing.

**Open: from the edge of a pin.** The edge must come from hardware, such as PWM. If a timer handler sets
the pin, the interrupt waits for that handler to end, and no other task can delay it. No wire is needed:
a pin senses its own output and interrupts [M]. In `src/bin/pin.rs`, 1000 rises of an open pin gave 1000
interrupts, in three runs on the ESP32-C6 and on each kind of core of the Pico 2.

| | ESP32-C6 | Pico 2 |
|---|---|---|
| Interrupt on an edge | per pin [C6 7.16.1] | per pin, latched until cleared [RP 9.5] |
| Second timer, used above | one in each of two timer groups, with an alarm [C6 14.1, 14.4.2] | four alarms, an interrupt for each [RP 12.8.3] |

## 2. DMA

Measure whether a DMA transfer reaches memory that the PMP or MPU denies to tasks, and whether the
chip's own bus filters stop it. `TRUSTED.md` assumes that no task controls such a device. This
gives tasks no access to DMA.

The answer may differ, because the chips start out differently:

| | ESP32-C6 | Pico 2 |
|---|---|---|
| Copy from memory to memory | yes [C6 4.4.3] | yes [RP 12.6] |
| Filters | APM: 16 address ranges [C6 16.3.2.2] | the DMA's own MPU, with 8 ranges [RP 12.6.6.3], and ACCESSCTRL [RP 10.6.2] |
| After power-up | DMA is in mode REE2, and blocked [C6 16.3.2.3] | every channel has the highest level, so levels stop nothing [RP 12.6.6.1] |
| Never filtered | a device in TEE mode [C6 16.3.2.3] | by level: a channel at the highest one. ACCESSCTRL can also refuse all DMA [RP 10.6.2] |
| Ranges that overlap | one that allows is enough [C6 16.3.2.3] | the lowest number decides [RP 12.6.6.3] |

What the ROM of the ESP32-C6 leaves in these registers after a load into RAM is unknown [?]: log them first.

- Privileged test code starts each transfer. No address comes from a task, the target is RAM that the
  test owns, and the engine is stopped before the end.
- Controls: a task's own access to the target faults; the same transfer works to an allowed buffer,
  and works again once the filter is open. Else a broken transfer looks like protection.
- Judge by the contents of the target, not only by the error flag.
- Try the two filters of the Pico 2 one at a time. The level of a channel locks when its control register
  is written [RP 12.6.6.1], so use a fresh channel or reset the block for each case.
- Try one overlap of ranges.

The filters know levels, not tasks. They cannot separate one task from another.

## 3. Watchdog

Today the kernel turns the watchdogs off, and a hang on the Pico 2 needs a hand on the BOOTSEL button.
`exit` already restarts into BOOTSEL by the watchdog, with a boot type in its scratch registers [RP 5.2.4.1].
Armed at boot and reloaded while the kernel is healthy, the same steps should end a hang too [?]. The
longest limit is about 16 seconds [RP 12.9, `LOAD`]. With the console on USB, `init` can wait longer than
that for a program to open it, so arm the watchdog afterwards, or reload it in that wait. On the ESP32-C6, a watchdog can interrupt first and
reset later [C6 15.2.1].

To decide: what counts as healthy. Reloading in the tick finds a stuck kernel, but not a stuck task.

## 4. SPI, and how tasks reach drivers

SPI looped back is a complete driver without an external device: a mutex for the bus, an interrupt at the end,
a semaphore for the task. The Pico 2 has a loopback mode (`LBM`) [RP 12.3]. The ESP32-C6 sends and
receives at once [C6 28.5.8.3]; that its GPIO matrix can join the two without a wire is not checked [?].

**Open question.** A task cannot ask a driver for anything, except to print and to switch the LED, and each of
these has its own system call. Two ways:

| | Driver call that the application registers | Device region for a task |
|---|---|---|
| How | like an interrupt handler: privileged and short | the PMP or MPU opens the registers to one task |
| Proofs | leaves `Layout` alone | changes `Layout` and its proofs |
| Trusted | the driver, which must check what the task passes | that the registers in the region can do no harm |
| Risk | more code in the kernel, with interrupts masked | a region may also hold other pins, or DMA |

## 5. Second core

Started: on the QEMU `virt` machines (RV32, RV64 and arm64), each of 4 cores runs a kernel of its own. The proofs hold
for each, since nothing interrupts the kernel entries of a core and no other core touches its instance.

Open: kernel objects that cores share, such as a semaphore that a task on one core gives to a task on another.
The proofs do not cover entries that overlap, so this needs a new model, not a driver. It is last, and large.

Also open: a second core on a real chip. There, memory order and caches count, which QEMU on x86 hides. The chips differ too:

- Pico 2: core 1 sleeps in the boot ROM until core 0 wakes it [RP 5.3].
- ESP32-C6: the second CPU is a low-power one, asleep by default [C6 3.9.2]. It can reach the main RAM
  [C6 3.7.1], and the PMP of the main CPU does not limit it.

## Still missing on the boards

- Pico 2: the text on UART0 is untested.
- Pico 2: starting from flash is untested on the RISC-V cores. On the Arm cores, only `blinky` was tried.
- ESP32-C6: from flash, only `blinky` was tried. The commands in [Blinky](../tests/qemu/README.md#blinky)
  that save the flash and write it back are untested.
- Pico 2: recovery from a hang without the button, see step 3.

Tests run from RAM. Writing flash needs the approval of the board's owner.
