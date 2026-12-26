#!/usr/bin/env python3
"""Check that the proofs have teeth: plant one bug at a time in a copy of
kernel-core and require that verification fails. The `spec-` ones weaken the
specification instead, which only the theorems about it can notice.

Usage: scripts/mutants.py [NAME...]     (default: all; needs `. scripts/env.sh`)
"""
import os, shutil, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
JOBS = int(os.environ.get("MUTANT_JOBS", min(8, (os.cpu_count() or 4) // 4 or 1)))

# name: (file, original text, planted bug). The text must occur exactly once.
MUTANTS = {
    "lowest-priority": ("sched.rs", "if self.prio[self.queue[i]] > self.prio[self.queue[best]]", "if self.prio[self.queue[i]] < self.prio[self.queue[best]]"),
    "not-fifo": ("sched.rs", "if self.prio[self.queue[i]] > self.prio[self.queue[best]]", "if self.prio[self.queue[i]] >= self.prio[self.queue[best]]"),
    "no-wake": ("sched.rs", "        self.wake();\n", ""),
    "early-wake": ("sched.rs", "if left == 1 {", "if left <= 2 {"),
    "tick-wakes-blocked": ("sched.rs", "if !self.blocked[i] && left > 0", "if left > 0"),
    "idle-priority": ("types.rs", "if 0 < level && level", "if level"),
    "ring-lifo": ("ring.rs", "let m = self.buf[self.head];", "let m = self.buf[self.len - 1];"),
    "ring-wrap": ("ring.rs", "if self.head + 1 < QUEUE_CAPACITY {", "if self.head < QUEUE_CAPACITY {"),
    "waiter-order": ("kernel.rs", "if self.sched.priority(t) > self.sched.priority(b)", "if self.sched.priority(t) >= self.sched.priority(b)"),
    "lost-wakeup": ("kernel.rs", "i < MAX_SEMAPHORES && self.semaphores[i] < u32::MAX", "i < MAX_SEMAPHORES && self.semaphores[i] < 1"),
    "give-and-count": ("kernel.rs", "                self.wake(k);\n                proof {", "                self.wake(k);\n                self.semaphores[i] = 1;\n                proof {"),
    "relock": ("kernel.rs", "Some(o) => if o == c {\n                self.finish(Status::Refused);", "Some(o) => if o == c {\n                self.finish(Status::Done);"),
    "self-deadlock": ("kernel.rs", "Some(o) => if o == c {\n                self.finish(Status::Refused);", "Some(o) => if o == c {\n                self.wait_for(Wait::Mutex(m), 0, limit);"),
    "foreign-unlock": ("kernel.rs", "Some(o) => o == c,", "Some(o) => true,"),
    "drop-mutex": ("kernel.rs", "self.set_owner(m, Some(t));", "self.set_owner(m, None);"),
    "no-inheritance": ("kernel.rs", "        self.inherit();\n", ""),
    "one-step-inheritance": ("kernel.rs", "                            changed = true;\n", ""),
    "stale-boost": ("kernel.rs", "            self.set_priority(t, self.base[t], Ghost(pre));\n", ""),
    "lost-message": ("kernel.rs", "                self.set_message(t, message);\n", ""),
    "sender-overtakes": ("kernel.rs", "        let first = ring.pop();\n", "        let first = self.message[c];\n"),
    "early-timeout": ("kernel.rs", "                if left == 1 {\n                    let k", "                if left <= 2 {\n                    let k"),
    "late-timeout": ("kernel.rs", "        self.limit[c] = limit;\n", "        self.limit[c] = match limit { Some(n) if n < u32::MAX => Some(n + 1), _ => limit };\n"),
    "no-timeouts": ("kernel.rs", "        self.limit[c] = limit;\n", ""),
    "silent-timeout": ("kernel.rs", "                    self.set_status(t, Status::TimedOut);\n", ""),
    "zero-limit-blocks": ("kernel.rs", "            self.finish(Status::TimedOut);\n            return;\n", ""),
    "limit-outlives-wait": ("kernel.rs", "        self.limit[t] = None;\n", ""),
    "signal-lost": ("kernel.rs", "                self.semaphores[i] = self.semaphores[i] + 1;\n", ""),
    "signal-overflow": ("kernel.rs", "i < MAX_SEMAPHORES && self.semaphores[i] < u32::MAX", "i < MAX_SEMAPHORES"),
    "interrupt-changes-result": ("kernel.rs", "            Event::Signal(i) => {\n                self.signal(i);\n", "            Event::Signal(i) => {\n                self.sem_give(i);\n"),
    "start-clears-units": ("kernel.rs", "        let t = self.sched.dispatch();\n        proof {\n            self.lemma_only_dispatched(pre);", "        let t = self.sched.dispatch();\n        self.semaphores[0] = 0;\n        proof {\n            self.lemma_only_dispatched(pre);"),
    "add-task-adds-units": ("kernel.rs", "                self.base[t] = priority.level;\n", "                self.base[t] = priority.level;\n                self.semaphores[0] = 1;\n"),
    "spec-any-waiter": ("spec.rs", '                &&& j < k ==> self.sched.prio[self.blocked[j]] < self.sched.prio[self.blocked[k]]\n', ""),
    "spec-any-equal-task": ("sched.rs", "            &&& forall|j: int| 0 <= j < k ==> prio[#[trigger] q[j]] < prio[t]\n", ""),
    "spec-any-boost": ("spec.rs", "    &&& forall|t: int| 0 <= t < prio.len() ==> #[trigger] justified(s, prio, t)\n", ""),
    "idle-blocks": ("kernel.rs", "if i >= MAX_SEMAPHORES || self.sched.current() == IDLE {\n            self.finish(Status::Refused);\n        } else if", "if i >= MAX_SEMAPHORES {\n            self.finish(Status::Refused);\n        } else if"),
}


def verify(tree):
    env = dict(os.environ, CARGO_TARGET_DIR=str(tree / "target/verus"), CARGO_BUILD_JOBS="4")
    p = subprocess.run(["cargo", "verus", "focus", "-p", "kernel-core", "--locked"], cwd=tree, env=env,
                       capture_output=True, text=True)
    results = [l for l in (p.stdout + p.stderr).splitlines() if "verification results" in l]
    return p.returncode, results[-1].split("::")[-1].strip() if results else "", p.stderr


def run(name, base):
    file, old, new = MUTANTS[name]
    tree = base / name
    shutil.copytree(ROOT, tree, ignore=lambda d, names: {".git", ".worktrees", "target"} & set(names) if Path(d) == ROOT else set())
    shutil.copytree(ROOT / "target/verus", tree / "target/verus", symlinks=True)
    path = tree / "crates/kernel-core/src" / file
    text = path.read_text()
    if text.count(old) != 1:
        return False, f"BROKEN MUTANT: text occurs {text.count(old)} times in {file}"
    path.write_text(text.replace(old, new))
    code, result, err = verify(tree)
    shutil.rmtree(tree)
    if code == 0:
        return False, "SURVIVED: the proofs accept this bug"
    if not result or result.endswith(" 0 errors"):
        first = next((l for l in err.splitlines() if l.startswith("error")), "no output")
        return False, f"BROKEN MUTANT: does not reach verification: {first}"
    return True, f"rejected ({result})"


def main():
    names = sys.argv[1:] or list(MUTANTS)
    if not (ROOT / "target/verus").is_dir():
        sys.exit("run scripts/check.sh first")
    bad = 0
    with tempfile.TemporaryDirectory(prefix="mutants-") as tmp, ThreadPoolExecutor(JOBS) as pool:
        for name, (ok, message) in zip(names, pool.map(lambda n: run(n, Path(tmp)), names)):
            print(f"[{'ok' if ok else 'FAIL'}] {name}: {message}", flush=True)
            bad += not ok
    print(f"mutants: {len(names) - bad}/{len(names)} rejected")
    sys.exit(bad != 0)


main()
