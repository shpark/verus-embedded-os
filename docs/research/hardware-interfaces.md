# Verifying the hardware-facing layer

Research notes of 2026-12-26, on `efd17f7`. Marks: **[M]** measured on our
boards, an ESP32-C6 (revision v0.1) and a Pico 2 (RP2350, version 2), **[S]** simulated by
us, **[P]** proven by us, **[R]** read in the cited source, **[J]** our judgement.

## Answer

Is only the kernel core verified? Nearly. The programs that save and restore tasks, and the
words for the PMP and MPU registers, are proven too. Drivers, the interrupt controller, the
timer, the trap glue, boot and the register writes themselves are only tested: about 1,660 lines.

Is the rest worth tackling? **Yes, but the hard part is not the proof.** It is to know what the
chip does. We found one place where the RP2350 breaks a rule that our isolation proof
assumes, and one where the registers in the ESP32-C6 manual delivered no interrupt. A proof from
the manuals would have found neither. And the first run on an ESP32-C6 showed that our own model of a
UART was wrong. So the order is:

1. Test the rules that we assume about the hardware, against RTL and boards.
2. Prove that the right protection registers are in force whenever a task runs.
3. Prove the timer's acknowledgement and the UART's receive path.
4. Prove the rule for interrupt lines that the kernel's atomicity rests on.

Leave clocks, pads, boot ROMs and the exit path to tests.

![Where the proof ends](figures/hw-trust.svg)

Grey: proven. The proofs use the rules, so with a wrong rule they say nothing about the chip.

## Case 1: RP2350, a rule that the chip breaks

`protect.rs` assumes that the lowest PMP entry that matches an address decides (`Pmp::allows`).
From this it proves that a task can do what its regions permit, and nothing else. The proof is
right, but the rule does not describe this chip.

![One region edge](figures/hw-fetch-edge.svg)

Grey: a task may execute a 16-bit instruction here. Not to scale.

The Hazard3 core of the RP2350 checks a fetch at `pc` and at `pc + 2`, and takes the execute bit
from the lowest entry that matches either, also for a 16-bit instruction. [S] We compared the rule
with that RTL near the edges of 20,000 random layouts, 2,000,000 addresses:

| Access | Differences |
|---|---|
| Load, store | 0 |
| 32-bit fetch | 0 |
| 16-bit fetch, the logic allows more | 31,532 |
| 16-bit fetch, the logic allows less | 300 |

[M] The chip does the same. We let user mode execute one instruction at each place
([log](../experimental/pmp-rtl/pico2/result.txt), and two more runs printed the same):

| Fetch of a 16-bit instruction | Our rule | RP2350 | ESP32-C6 |
|---|---|---|---|
| 2 bytes below the code | refused | **runs** | refused |
| Start of the code | runs | runs | runs |
| Last 2 bytes of the code, stack above | runs | **refused** | runs |
| Stack | refused | refused | refused |

- **Effect:** a task can run one 16-bit instruction in the two bytes below its code. It cannot run the
  last two bytes of code if a stack follows directly. [J] The harm is small, and the present
  layout for the Pico 2 has no kernel memory below the code.
- **Why nobody noticed:** no test tried a fetch right at an edge, and reading the registers back
  shows nothing.
- **Fix:** put the real rule for fetches into `protect.rs`, demand a guard of two bytes in `Layout`, and
  prove isolation again with both. Until then `TRUSTED.md` lists the difference, and the linker script
  keeps kernel memory away from there.

The same chip also has the read and execute bits of the PMP swapped (erratum RP2350-E6). [R] The
[commit that fixed it](https://github.com/Wren6991/Hazard3/commit/7d37029) says that the header of
the tests had the same mistake. A test that shares its constants with the code cannot find such an
error. [S] With the bit order of the ISA manual, our comparison reports 761,998 wrong loads.

## Case 2: ESP32-C6, the documented registers did nothing

![Two register blocks for one job](figures/hw-c6-interrupts.svg)

Dashed: documented, but no interrupt came through it.

[M] A software interrupt on line 9 gave the following. Two different programs agree. Ours
([log](../experimental/uart-rx/esp32c6/result.txt)) tried INTPRI, PLIC_MX, PLIC_MX, INTPRI, twice:

| Enabled in | Trap |
|---|---|
| nothing | none |
| INTPRI, `0x600C5000`, as the manual says | none |
| PLIC_MX, `0x20001000`, not in the manual | `mcause = 0x80000009`, line 9 |

Here, a driver proven against the manual would have been a proven driver that gets no interrupt.
[R] Espressif's own software uses the second block. The next two points come from
a probe made for the port, which is not part of this repository:

- [M] After a load into RAM the ROM leaves all PMP entries off, but `mideleg` is `0x111`: some
  interrupts go to user mode until the kernel clears it.
- [M] User mode can write the CSRs `0x800` to `0x803` and `0x805`, among others. The PMP does not
  cover CSRs, so all tasks share a channel that `Layout` does not know.
- [R] Erratum CPU-863: a misaligned load right before a store may be checked with the rights of the
  store. A rule about single accesses cannot say this. It can stop a task that did nothing wrong.

## Case 3: a UART that does not wait for the proof

A driver shares its registers with a machine that runs by itself. Between any two accesses a byte
may arrive. A model of memory, where a value stays until someone writes, proves false things here.

![A device that moves by itself](figures/hw-model.svg)

The usual mistake is to empty the FIFO and then clear the interrupt:

![Clearing last can lose a wakeup](figures/hw-lost-wakeup.svg)

[P] [`uart_rx.rs`](../experimental/uart-rx/uart_rx.rs) proves the order that the ESP32-C6 port uses:
clear, look, take. The device may take any steps in between.

- While the FIFO has not overflowed, bytes come out in the order in which they came, and none twice.
- When `read` returns `None`, an interrupt is pending exactly if a byte waits. So no wakeup is lost,
  and interrupts end. This is about that one moment. That the interrupt reaches the CPU, and the
  handler wakes the task, needs the interrupt controller and is not part of it.
- The other order can lose a wakeup in the model. This is a theorem too, not a failed proof.
- All six planted bugs are rejected.

What it does not say:

- `while let Some(b) = read()` need not end, if bytes come faster than the loop. With a bound it
  ends, but may leave a byte without an interrupt. `drain_at_most` tells its caller when.
- After an overflow nothing is proven about the bytes. The driver of the port sees the flag and resets
  the FIFO; that is not in the proof yet.
- Whoever creates the token `Uart` vouches that the address belongs to this UART, and that no other
  code uses it.
- The model must be true, see below. The manual of the ESP32-C6 says in one place that the interrupt comes
  at the threshold, and in another that it comes above it. Neither chip's manual says clearly whether
  a cleared interrupt comes back while bytes wait. The model leaves this open, so the proof holds for both.

### What the ESP32-C6 said

[M] We ran the same clauses against the ESP32-C6: 100,000 random rounds, 40,457 bytes ([log](../experimental/uart-rx/esp32c6/result.txt)).
Two more runs of the same sequence printed the same.

- **No violation without overflow.** An arrival raised the interrupt, taking a byte did not lower it, and
  bytes came in order. Whether it can fall while nobody touches the UART was not checked.
- **The interrupt comes back.** Cleared while bytes wait, it was up again in 10,926 of 10,926 cases.
  Also when a byte came between the look and the clear, its interrupt was not lost. So the usual
  mistake above seems harmless on this chip, but arrivals during an access were not tried. The proven
  order does not depend on it.
- **The threshold** counts as reached at the number itself, not above it.
- **The model was wrong about overflow.** We had assumed that a byte that finds the FIFO full
  disappears. In fact wrong bytes came out, as if new ones overwrite those that wait:

| Sent, none taken | Came out | Wrong |
|---|---|---|
| 132 | 132 | 0 |
| 133 | 132 | 1 |
| 200 | 132 | 68 |

The next byte sent after that came out wrong too. After a reset of the FIFO, bytes were right again. So the first version of our theorem,
bytes in order whatever happens, was proven and false on this chip. It now holds only without
overflow. The manual gives 128 bytes for the FIFO, and the chip held 132 in loopback.

### What the RP2350 said

[M] Its UART is an Arm PL011. With its FIFO off it has the threshold of the model, one byte: 100,000 random
rounds, some of them idle, 16,693 bytes, no violation ([log](../experimental/uart-rx/pico2/result.txt)).
Two more runs printed the same.
But where the model leaves the choice to the chip, it chooses the opposite:

| | ESP32-C6 | RP2350, FIFO off, unless noted |
|---|---|---|
| After a clear while a byte waits (some clears came twice) | on, 10,926 of 10,926 | **off, 16,488 of 16,488** |
| Last byte taken, not cleared | stays on | goes off, 8,301 of 8,301 |
| Too many bytes | wrong bytes come out | extra bytes are lost, the rest is right (FIFO on) |

- **So the lost wakeup is real here.** Look, a byte comes, clear: the byte waited with no interrupt. In
  the same sequence of steps the ESP32-C6 raised it again. So a driver can pass this test on one chip and
  leave a byte lying on the other. The proof forbids the order on both.
- **With the FIFO on, the model does not fit.** The interrupt comes when the FIFO reaches 4 bytes, and
  after a clear a sixth byte did not raise it again. Fewer bytes need the timeout interrupt, which
  only shows up if it is enabled.
- **The driver of the kernel** (`pl011.rs`) uses the FIFO, enables both and never clears by hand. Used
  this way, 5,000 bursts of 1 to 12 bytes always raised one of the two raw flags, came in
  order, and left both flags low. This tests the pattern. It is no proof, does not run the kernel's
  code, and does not show that the interrupt reaches the CPU.

## What a proof would have caught here

From the history of this repository, and one new finding:

| Problem | Would a proof catch it? |
|---|---|
| A timer interrupt that falls late counted as an extra tick (`ba5ff2a`) | Yes, if the model lets it fall late |
| ESP32-C6 `timer::ack` read the flag, then always cleared it: an alarm in between was lost. Found by reading in this work, now fixed | Yes, with a device that moves by itself |
| `putc` looked for room, then wrote; another task could come between (`ba5ff2a`) | Yes |
| Two faults at once stopped an innocent task (`77d0408`) | Only with pending faults in the model |
| The NVIC priority was written as a byte; the manual of the RP2350 allows only words (on our chip a byte worked) | Only if the model has access widths |
| Swapped PMP bits, wrong register block, fetch at an edge, FIFO after an overflow | No. The model itself was wrong |

## What others have done

| Work | Device model | Proven | Cost and limits |
|---|---|---|---|
| [Lightbulb](https://adam.chlipala.net/papers/LightbulbPLDI21/LightbulbPLDI21.pdf), PLDI 2021 | none: traces of register accesses, reads return anything | application down to a RISC-V core | about 4 person-years; polling only |
| [CertiKOS drivers](https://www.cs.columbia.edu/~rgu/publications/pldi16-chen.pdf), PLDI 2016 | state machines | serial port and interrupt controllers, with interrupts | about 7 person-months; found 2 bugs; timer left out |
| [Pancake Ethernet driver](https://trustworthy.systems/publications/papers/Tyler_LZSWTH_26.pdf), PLOS 2026 | contracts on each access | protocol, queues, buffers | 11.5 person-weeks for 362 lines; found 3 bugs |
| [xv6 on RISC-V](https://arxiv.org/abs/2609.04043), 2026 | UART, PLIC and disk as threads of their own | whole kernel, safety only | 1.6 million lines of proof; models tested in QEMU only |
| [Atmosphere](https://mars-research.github.io/doc/2025-sosp-atmo.pdf), SOSP 2025, in Verus | trusted | kernel and page tables | drivers, interrupt controller and boot trusted |
| [Veld](https://mars-research.github.io/doc/2024-kisv-veld.pdf), KISV 2024, in Verus | state machine that steps at any time | parts of simple drivers | early prototype |
| [Miralis](https://charlycst.github.io/papers/virtual-firmware-monitor.pdf), SOSP 2025 | translated from the official Sail model | firmware monitor, by model checking | found 21 bugs in itself |
| [I2C controller from RTL](https://www.trustworthy.systems/publications/papers/Murphy_RRGTPTH_25.pdf), PLOS 2025 | derived from the Verilog | register part of the model | 1,414 lines of model for one block; not finished |

A verified core with a trusted hardware layer is therefore normal. We found no driver for a
microcontroller that is proven in Verus down to its registers. We searched the web, not all literature.

## Plan

**1. Test the rules.** The comparison with the RTL takes five seconds and could run in CI. It should also cover write ordering:
change an entry, return to the task at once, and fetch. For the
boards: try reads, writes and fetches around every region edge as a task, and compare with the rule.
For devices: random operations, checked against each clause of the model. Record the chip's revision
with each result. The prediction should come from the same source as the proof; our C++ copy of the rule
is a weakness.

![How rule and chip are kept together](figures/hw-loop.svg)

**2. Installing the registers.** Wanted theorem: *whenever a task runs, the registers hold the words
for exactly its regions.* It needs a linear token for the registers, the order of the writes, and
every way back to a task. The contract of `pmp` left the last of its five entries open, which this
theorem needs; a branch now closes that. Trusted: that a write takes effect before `mret`.

**3. Timer and UART.** For the timer: `ack` says true at most once for each deadline, and no deadline
is forgotten. Ports differ: SysTick and the ESP32-C6 timer merge late ticks, the RISC-V timer
delivers each. The kernel proves sleeps in ticks, not in time, so the text must say which.

**4. Interrupt lines.** Kernel entries are indivisible on Armv8-M only if every enabled line has the
kernel's priority. The firmware sets it for the lines it enables, but never turns off others that
earlier code may have left on. A proof would demand that first step.

**Not now.** DMA goes around the PMP and MPU. Turn it off at boot, keep it out of reach of tasks, and let
no privileged code start a transfer to an address that a task chose. For late bus errors even the
[model of Arm-A exceptions](https://arxiv.org/abs/2412.15140) gives no meaning. Time limits need measured or
analysed execution times. Boot and clocks would only restate the manual.

## The case against

- A hand-written model moves trust from readable code to a less readable specification.
- Errata, clocks and wiring cause many failures of real boards, and no proof sees them.
- Each new chip needs its own model.

[J] This is why step 1 comes first, and why models should promise little: only the registers that a
driver uses, and any value where the manual is vague.

## Discussion with Codex and agy

Both gave their view before they saw ours.

| | Codex | agy (Gemini) |
|---|---|---|
| Worth it? | Selectively | Selectively; no full models of chips |
| First | Installing PMP and MPU registers | The same |
| Then | Interrupt controller, timer, UART | Interrupt controller, UART, timer |
| Never | Vendor boot | Boot |
| Strongest objection | Months spent on a second copy of the manual | Trust moves into models that nobody checked |

After case 1, both changed their order: testing the rules comes before proving with them. agy also
asked for tests of write ordering: whether a cleared interrupt or a new PMP entry is in force before
the next task runs. Codex asked for the repaired proof in case 1, and noted that a pending interrupt
is not yet a woken task. Both points are in the text above or in the plan.

## Not checked

- Case 2 on another revision, or with another source of interrupts.
- UARTs with a real line: all tests looped the UART back inside the chip, and
  arrivals in the middle of an access were not tested.
- The papers were read in part, for what the table says. Each entry was checked against the paper by
  a second reader.
