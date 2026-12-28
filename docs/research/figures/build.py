#!/usr/bin/env python3
"""Draw the figures of docs/research with https://github.com/shpark/clean-figures.

Usage: CLEAN_FIGURES=PATH/TO/clean-figures docs/research/figures/build.py
"""
import os
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
BESIDE = [HERE.parents[3] / name for name in ("clean-figures", "plain-figures")]      # the kit had the second name before
KIT = Path(os.environ.get("CLEAN_FIGURES") or next(filter(Path.exists, BESIDE), BESIDE[0]))
sys.path.insert(0, str(KIT / "skills/clean-figures/scripts"))
from cleanfig import figure, main, waveform


@figure("hw-trust", "Where the proof ends",
        "Four layers from top to bottom. Kernel core: proven. Values for the hardware, which are context programs and PMP and MPU words: proven. "
        "Firmware that writes them, and drivers, traps and boot: tested. Rules that say what the hardware does: assumed. The chip is below all of them.",
        "Grey: proven. The proofs use the rules, so a wrong rule makes a proven theorem false on the chip.")
def _(f):
    w, h, gap = 330, 50, 26
    rows = [("Kernel core", "scheduling, IPC, time limits, isolation", "bar", "proven"),
            ("Values for the hardware", "context programs, PMP and MPU words", "bar", "proven"),
            ("Firmware", "register writes, drivers, traps, boot", "wave", "tested"),
            ("Chip", "RP2350, ESP32-C6", "wave", "")]
    for i, (name, detail, cls, state) in enumerate(rows):
        y = i * (h + gap)
        f.box(0, y, w, h, name, detail, cls=cls, name=True)
        if state:
            f.text(-12, y + h / 2 + 5, state, "end")
        if i:
            f.line((w / 2, y - gap), (w / 2, y), arrow="end")
    x, y = w + 60, h + gap
    f.box(x, y, 170, h, "Hardware rules", "assumed", name=True)
    f.line((x, y + h / 2), (w, y + h / 2), arrow="end")
    f.line((x + 85, 3 * (h + gap) + h / 2), (x + 85, y + h), cls="wave second", arrow="end")
    f.line((w, 3 * (h + gap) + h / 2), (x + 85, 3 * (h + gap) + h / 2), cls="wave second")
    f.text(x + 97, y + h + 45, "test the rules", "start")
    f.text(x + 97, y + h + 63, "against the chip", "start")


@waveform("hw-lost-wakeup", "Clearing last can lose a wakeup",
          "The handler finds the FIFO empty at 4, a byte arrives at 6 and raises the interrupt, the handler clears the interrupt at 8 and leaves at 10. From then on a byte waits with no interrupt pending.",
          "The byte that arrives between the look and the clear waits without an interrupt. If the handler clears first and then looks, it either sees the byte or leaves its interrupt pending. "
          "Grey: running. Illustrative times. This chip does not raise the interrupt again by itself.",
          scale=[(0, 0), (20, 560)], unit="steps", ticks=[0, 4, 6, 8, 10, 20])
def _(w):
    w.lane("Handler", [(2, 10, "run", "")])
    w.bit("Byte waits", 0, [6])
    w.bit("Interrupt", 0, [6, 8])
    w.guide(4)
    w.guide(8)
    w.span(8, 20, "nobody comes for the byte")


@figure("hw-fetch-edge", "One region edge, as proven and as built",
        "Memory with kernel memory below the code of a task and a stack above it. The rule in the proof lets the task execute exactly the code. "
        "The RTL of the RP2350 also lets it execute a 16-bit instruction in the last two bytes below the code, and refuses one in the last two bytes of the code.",
        "Grey: a task may execute a 16-bit instruction here. The chip's logic checks the address and the address plus 2, and obeys the first entry that matches either. Not to scale.")
def _(f):
    w, x2 = 150, 330
    f.text(75, -14, "Rule in the proof", "middle", "name")
    f.text(x2 + 75, -14, "RTL of the RP2350", "middle", "name")
    for x in (0, x2):
        f.rect(x, 0, w, 60, "wave")
        f.text(x + 75, 35, "Stack")
        f.rect(x, 180, w, 60, "wave")
        f.text(x + 75, 222, "Other memory")
    f.rect(0, 60, w, 120, "bar")
    f.text(75, 125, "Code")
    f.rect(x2, 60, w, 16, "wave")
    f.rect(x2, 76, w, 104, "bar")
    f.text(x2 + 75, 133, "Code")
    f.rect(x2, 180, w, 16, "bar")
    f.line((w, 60), (x2, 60), cls="guide")
    f.line((w, 180), (x2, 180), cls="guide")
    f.text(x2 + w + 14, 73, "last 2 bytes: refused", "start")
    f.text(x2 + w + 14, 193, "2 bytes below: allowed", "start")


@figure("hw-c6-interrupts", "Two register blocks for one job on the ESP32-C6",
        "A device source goes through the interrupt matrix to a CPU line. Two blocks of registers claim to enable the lines. The one in the manual, INTPRI at 0x600C5000, had no effect. "
        "The one that the manual does not mention, PLIC_MX at 0x20001000, delivers the interrupt.",
        "Dashed: documented, but no interrupt came through it. Measured once on revision v0.1 with a software interrupt. A proof written from the manual would be about the dashed path.")
def _(f):
    f.box(0, 65, 120, 50, "Source", "device", name=True)
    f.box(170, 65, 120, 50, "Matrix", "source to line", name=True)
    f.line((120, 90), (170, 90), arrow="end")
    f.box(350, 0, 170, 50, "INTPRI", "0x600C5000", name=True)
    f.box(350, 130, 170, 50, "PLIC_MX", "0x20001000", name=True)
    f.box(580, 65, 90, 50, "CPU", "line 9", name=True)
    f.line((290, 80), (320, 80), (320, 25), (350, 25), cls="wave second", arrow="end")
    f.line((520, 25), (625, 25), (625, 65), cls="wave second", arrow="end")
    f.line((290, 100), (320, 100), (320, 155), (350, 155), arrow="end")
    f.line((520, 155), (625, 155), (625, 115), arrow="end")
    f.text(435, -10, "in the manual")
    f.text(435, 200, "not in the manual")


@figure("hw-model", "A device that moves by itself",
        "Two rows. The driver performs three register accesses: clear, look, take. Before and after each access the device may take any number of steps, such as a byte arriving. "
        "The proof must hold for every such run.",
        "Between two accesses the device may take any number of steps. The model says which steps exist, and the proof covers all of them.")
def _(f):
    f.text(-14, 25, "Driver", "end", "name")
    f.text(-14, 125, "Device", "end", "name")
    for i, name in enumerate(["clear", "look", "take"]):
        x = 90 + i * 190
        f.rect(x, 0, 80, 40, "bar")
        f.text(x + 40, 25, name)
        f.line((x + 40, 40), (x + 40, 120), arrow="both" if i else "end")
    f.line((0, 120), (590, 120))
    for i, name in enumerate(["any steps"] * 4):
        x = [45, 225, 415, 550][i]
        f.text(x, 142, name)


@figure("hw-loop", "How rule and chip are kept together",
        "A cycle of three parts. The rule is used by the Verus proof about the driver. The same rule is run as a program that predicts what the chip does. Random tests on the RTL and on the boards are compared with the prediction. A difference changes the rule, and the proof is run again.",
        "The proof covers all runs of the model. The tests ask whether the model is true. Neither replaces the other.")
def _(f):
    f.box(0, 60, 130, 56, "Rule", "one source", name=True)
    f.box(220, 0, 170, 56, "Proof", "for all runs", cls="bar", name=True)
    f.box(220, 120, 170, 56, "Prediction", "rule as a program", name=True)
    f.box(480, 0, 160, 56, "Driver", "runs on the chip", name=True)
    f.box(480, 120, 160, 56, "Comparison", "RTL, boards", name=True)
    f.line((65, 60), (65, 28), (220, 28), arrow="end")
    f.line((65, 116), (65, 148), (220, 148), arrow="end")
    f.line((390, 28), (480, 28), arrow="end")
    f.line((390, 148), (480, 148), arrow="end")
    f.line((560, 176), (560, 210), (-30, 210), (-30, 88), (0, 88), cls="wave second", arrow="end")
    f.text(265, 230, "a difference corrects the rule")


# Only the SVG files are kept; give a directory to get the HTML fragments too.
out = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(tempfile.mkdtemp())
main(str(out))
for svg in out.glob("*.svg"):
    (HERE / svg.name).write_bytes(svg.read_bytes())
