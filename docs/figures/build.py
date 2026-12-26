#!/usr/bin/env python3
"""Draw the figures of the documentation with https://github.com/shpark/plain-figures.

Usage: PLAIN_FIGURES=PATH/TO/plain-figures docs/figures/build.py
"""
import os
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
KIT = Path(os.environ.get("PLAIN_FIGURES", HERE.parents[2] / "plain-figures"))
sys.path.insert(0, str(KIT / "skills/plain-figures/scripts"))
from plainfig import figure, main, waveform


@figure("layers", "Layers of the kernel",
        "From top to bottom: application tasks; the task API and system calls; the verified kernel core with scheduler, semaphores, mutexes and queues; "
        "the architecture layer for RISC-V, arm64 and Armv8-M; the board layer. System calls go from the API through the architecture layer into tasks.rs, which calls the core.",
        "Only the grey part is verified. It has no unsafe code and never touches hardware.")
def _(f):
    w, h, gap = 440, 46, 30
    rows = [("Tasks", "src/bin: m1, ipc, mutex, timeout, interrupt, stress", "wave"),
            ("Task API and glue", "sync.rs, tasks.rs: stacks, contexts, system calls", "wave"),
            ("Kernel core", "kernel.rs, sched.rs, ring.rs", "bar"),
            ("Architecture", "arch/: riscv, arm64, armv8m", "wave"),
            ("Board", "board/: console, timer, interrupts, exit", "wave")]
    # The core is beside the path from tasks to hardware, not on it.
    path = [rows[0], rows[1], rows[3], rows[4]]
    for i, (name, detail, cls) in enumerate(path):
        y = i * (h + gap)
        f.rect(0, y, w, h, cls)
        f.text(14, y + 19, name, "start", "name")
        f.text(14, y + 37, detail, "start")
        if i:
            f.line((w / 2, y - gap), (w / 2, y), arrow="both")
    y = h + gap
    f.rect(w + 90, y - 12, 190, 70, "bar")
    f.text(w + 185, y + 8, "Kernel core", "middle", "name")
    f.text(w + 185, y + 27, "spec.rs, theorems.rs,")
    f.text(w + 185, y + 45, "kernel.rs, sched.rs, ring.rs")
    f.line((w, y + h / 2), (w + 90, y + h / 2), arrow="both")
    f.text(w + 45, y + h / 2 - 9, "step")


@figure("task-states", "States of a task",
        "Three states: ready, sleeping and blocked. The scheduler runs the best ready task. sleep(n) moves the running task to sleeping, the n-th tick moves it back. "
        "A call on an unavailable object moves it to blocked, and a hand-over by another task or an interrupt handler, or the end of its time limit, moves it back.",
        "The running task is one of the ready ones. Only ticks end a sleep. Another task, an interrupt handler or a tick ends a block.")
def _(f):
    r = 44
    f.state(300, 70, "READY", "(one runs)", r=r)
    f.state(60, 70, "SLEEPING", r=r)
    f.state(540, 70, "BLOCKED", r=r)
    f.bend(f.rim(300, 70, -150, r), (220, 20), (140, 20), f.rim(60, 70, -30, r))
    f.bend(f.rim(60, 70, 30, r), (140, 120), (220, 120), f.rim(300, 70, 150, r))
    f.bend(f.rim(300, 70, -30, r), (380, 20), (460, 20), f.rim(540, 70, -150, r))
    f.bend(f.rim(540, 70, 150, r), (460, 120), (380, 120), f.rim(300, 70, 30, r))
    f.text(180, 18, "sleep(n)")
    f.text(180, 132, "n-th tick")
    f.text(420, 18, "object unavailable")
    f.text(420, 132, "handed over")
    f.text(420, 150, "or time limit")


@waveform("preemption", "A tick preempts a task",
          "A low-priority task runs until the tick at 4 µs. The kernel saves its context, steps the scheduler and restores the high-priority task, which has just woken. "
          "It runs until 14 µs and then sleeps. The kernel runs again, and the low-priority task continues at 16 µs.",
          "Interrupts stay masked while the kernel runs, so each entry is one indivisible step of the verified state machine. "
          "Grey: running. Empty box: ready. Illustrative times.",
          scale=[(0, 0), (22, 620)], unit="µs", ticks=[0, 4, 6, 14, 16, 22])
def _(w):
    w.lane("High", [(6, 14, "run", "high"), ])
    w.lane("Kernel", [(4, 6, "run", ""), (14, 16, "run", "")])
    w.lane("Low", [(0, 4, "run", "low"), (4, 16, "wait", ""), (16, 22, "run", "low")])
    w.message("Low", 4, "Kernel", 4, "tick")
    w.message("Kernel", 6, "High", 6)
    w.message("High", 14, "Kernel", 14, "sleep")
    w.message("Kernel", 16, "Low", 16)


@waveform("inheritance", "Priority inheritance through two mutexes",
          "Four tasks with priorities high 4, mid 3, link 2 and low 1. Low holds mutex A. Link holds B. High waits for B from 7, and link waits for A from 8. "
          "Mid is ready from 10. Low runs at priority 4 until it unlocks A at 18. Link then runs at priority 4 until it unlocks B at 22. High runs until 26. Only then mid runs. "
          "After unlocking, low and link are ready again at their own priorities.",
          "Mid outranks low and link, yet waits: both inherit the priority of high while high depends on them. "
          "Grey: running. Empty box: ready. Line: blocked or asleep. Illustrative times, in the order of the test src/bin/mutex.rs.",
          scale=[(0, 0), (30, 620)], unit="ticks", ticks=[0, 4, 7, 10, 18, 22, 26, 30])
def _(w):
    w.lane("High (4)", [(6, 7, "run", ""), (22, 26, "run", "has B")])
    w.lane("Mid (3)", [(10, 26, "wait", "ready"), (26, 30, "run", "mid")])
    w.lane("Link (2)", [(4, 6, "run", ""), (6, 7, "wait", ""), (7, 8, "run", ""), (18, 22, "run", "has A, B"), (22, 30, "wait", "ready")])
    w.lane("Low (1)", [(0, 4, "run", "has A"), (4, 8, "wait", ""), (8, 18, "run", "has A"), (18, 30, "wait", "ready")])
    w.span(7, 22, "link and low run at priority 4")


@figure("frames", "Saved context of a task",
        "Three stacks, higher addresses at the top. RISC-V: 32 words written by the trap handler: general registers, then mepc and mstatus. "
        "arm64: 34 words written by the handler: x0 to x30, elr, spsr. Armv8-M: 18 words: 8 stacked by hardware, and 10 saved by the handler.",
        "Each port keeps the whole context on the task's own stack, so a context is one pointer. "
        "Grey: written by the hardware on exception entry. Higher addresses at the top. Not to scale.")
def _(f):
    h, w = 40, 170
    cols = [("RISC-V", "32 words", [("padding", 0), ("mepc, mstatus", 0), ("s0 to s11", 0), ("t0 to t6, a0 to a7", 0), ("ra, tp", 0)]),
            ("arm64", "34 words", [("padding", 0), ("elr, spsr", 0), ("x19 to x30", 0), ("x8 to x18", 0), ("x0 to x7", 0)]),
            ("Armv8-M", "18 words", [("pc, xpsr", 1), ("r12, lr", 1), ("r0 to r3", 1), ("exc_return", 0), ("psplim, r4 to r11", 0)])]
    for i, (name, size, parts) in enumerate(cols):
        x = i * (w + 50)
        f.text(x + w / 2, -28, name, "middle", "name")
        f.text(x + w / 2, -10, size)
        for k, (label, hw) in enumerate(parts):
            f.rect(x, k * h, w, h, "bar" if hw else "wave")
            f.text(x + w / 2, k * h + 25, label)


@figure("refinement", "What the proof says",
        "Top row: abstract state before, an arrow named next, abstract state after. Bottom row: Kernel before, an arrow named step(event), Kernel after. "
        "Vertical arrows named view lead from each Kernel to its abstract state.",
        "For every event, running step and then taking the abstract view gives a state that next allows. "
        "The other properties are proven about the abstract states, without looking at the code.")
def _(f):
    w, h, dx, dy = 190, 58, 350, 130
    for x, when in ((0, "before"), (dx, "after")):
        f.box(x, 0, w, h, "State", when, name=True)
        f.box(x, dy, w, h, "Kernel", when, name=True)
        f.line((x + w / 2, dy), (x + w / 2, h), cls="wave second", arrow="end")
        f.text(x + w / 2 + 12, (dy + h) / 2 + 5, "view", "start")
    f.line((w, h / 2), (dx, h / 2), arrow="end")
    f.text((w + dx) / 2, h / 2 - 10, "next(event)")
    f.line((w, dy + h / 2), (dx, dy + h / 2), arrow="end")
    f.text((w + dx) / 2, dy + h / 2 - 10, "step(event)")


# Only the SVG files are kept; give a directory to get the HTML fragments too.
out = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(tempfile.mkdtemp())
main(str(out))
for svg in out.glob("*.svg"):
    (HERE / svg.name).write_bytes(svg.read_bytes())
