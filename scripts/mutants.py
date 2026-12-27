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

# name: (file, original text, planted bug, occurrences if not one). In context.rs and
# memory.rs the bug goes into the code and its description alike, so that only the
# theorems can notice.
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
    "give-and-count": ("kernel.rs", "                self.wake_blocked_at(k);\n                proof {", "                self.wake_blocked_at(k);\n                self.semaphores[i] = 1;\n                proof {"),
    "relock": ("kernel.rs", "Some(o) => if o == c {\n                self.set_current_status(Status::Refused);", "Some(o) => if o == c {\n                self.set_current_status(Status::Done);"),
    "self-deadlock": ("kernel.rs", "Some(o) => if o == c {\n                self.set_current_status(Status::Refused);", "Some(o) => if o == c {\n                self.wait_for(Wait::Mutex(m), 0, timeout);"),
    "foreign-unlock": ("kernel.rs", "Some(o) => o == c,", "Some(o) => true,"),
    "drop-mutex": ("kernel.rs", "self.set_owner(m, Some(t));", "self.set_owner(m, None);"),
    "no-inheritance": ("kernel.rs", "        self.update_inherited_priorities();\n", ""),
    "one-step-inheritance": ("kernel.rs", "                            changed = true;\n", ""),
    "stale-boost": ("kernel.rs", "            self.set_priority(t, self.base[t], Ghost(pre));\n", ""),
    "lost-message": ("kernel.rs", "                self.set_message(t, message);\n", ""),
    "sender-overtakes": ("kernel.rs", "        let first = ring.pop();\n", "        let first = self.message[c];\n"),
    "early-timeout": ("kernel.rs", "                if left == 1 {\n                    let k", "                if left <= 2 {\n                    let k"),
    "late-timeout": ("kernel.rs", "        self.timeout[c] = timeout;\n", "        self.timeout[c] = match timeout { Some(n) if n < u32::MAX => Some(n + 1), _ => timeout };\n"),
    "no-timeouts": ("kernel.rs", "        self.timeout[c] = timeout;\n", ""),
    "silent-timeout": ("kernel.rs", "                    self.set_status(t, Status::TimedOut);\n", ""),
    "zero-limit-blocks": ("kernel.rs", "            self.set_current_status(Status::TimedOut);\n            return;\n", ""),
    "limit-outlives-wait": ("kernel.rs", "        self.timeout[t] = None;\n", ""),
    "signal-lost": ("kernel.rs", "                self.semaphores[i] = self.semaphores[i] + 1;\n", ""),
    "signal-overflow": ("kernel.rs", "i < MAX_SEMAPHORES && self.semaphores[i] < u32::MAX", "i < MAX_SEMAPHORES"),
    "interrupt-changes-result": ("kernel.rs", "            Event::Signal(i) => {\n                self.signal(i);\n", "            Event::Signal(i) => {\n                self.sem_give(i);\n"),
    "start-clears-units": ("kernel.rs", "        let t = self.sched.dispatch();\n        proof {\n            self.lemma_only_dispatched(pre);", "        let t = self.sched.dispatch();\n        self.semaphores[0] = 0;\n        proof {\n            self.lemma_only_dispatched(pre);"),
    "add-task-adds-units": ("kernel.rs", "                self.base[t] = priority.level;\n", "                self.base[t] = priority.level;\n                self.semaphores[0] = 1;\n"),
    "spec-any-waiter": ("spec.rs", '                &&& j < k ==> self.sched.prio[self.blocked[j]] < self.sched.prio[self.blocked[k]]\n', ""),
    "spec-any-equal-task": ("sched.rs", "            &&& forall|j: int| 0 <= j < k ==> prio[#[trigger] q[j]] < prio[t]\n", ""),
    "spec-any-boost": ("spec.rs", "    &&& forall|t: int| 0 <= t < prio.len() ==> #[trigger] priority_has_source(s, prio, t)\n", ""),
    "idle-blocks": ("kernel.rs", "if i >= MAX_SEMAPHORES || self.sched.current() == IDLE {\n            self.set_current_status(Status::Refused);\n        } else if", "if i >= MAX_SEMAPHORES {\n            self.set_current_status(Status::Refused);\n        } else if"),
    "stop-idle": ("kernel.rs", "Event::Stop => if self.sched.current() == IDLE {", "Event::Stop => if false {"),
    "stop-lets-go-on": ("kernel.rs", "self.wait_for(Wait::Stopped, 0, None);", "self.set_current_status(Status::Done);"),
    "spec-stop-wakes": ("spec.rs", "Wait::Stopped => s.timeout[t] is None,", "Wait::Stopped => true,"),
    "riscv-lost-scratch": ("context.rs", "Op::ReadSys { reg: 1, sys: Sys::Scratch }", "Op::ReadSys { reg: 1, sys: Sys::Pc }", 2),
    "riscv-slot-clash": ("context.rs", "Op::Store { reg: 1, slot: STATUS }", "Op::Store { reg: 1, slot: PC }", 2),
    "riscv-base-overwritten": ("context.rs", "Op::WriteSys { sys: Sys::Scratch, reg: 31 }", "Op::Load { reg: 31, slot: 31 }", 2),
    "arm64-pc-before-save": ("context.rs", "Op::ReadSys { reg: 0, sys: Sys::Status }", "Op::ReadSys { reg: 0, sys: Sys::Pc }", 2),
    "arm64-no-stack-pointer": ("context.rs", "Op::WriteSys { sys: Sys::Sp, reg: 0 }", "Op::WriteSys { sys: Sys::Pc, reg: 0 }", 2),
    "arm64-outside-area": ("context.rs", "Op::Store { reg: 0, slot: STATUS }", "Op::Store { reg: 0, slot: ARM64_SAVE_AREA }", 2),
    "arm64-thread-lost": ("context.rs", "Op::WriteSys { sys: Sys::Thread, reg: 0 }", "Op::WriteSys { sys: Sys::Status, reg: 0 }", 2),
    "v8m-limit-overwritten": ("context.rs", "Op::Store { reg: 14, slot: V8M_EXC_RETURN }", "Op::Store { reg: 14, slot: V8M_SP_LIMIT }", 2),
    "v8m-control-lost": ("context.rs", "Op::WriteSys { sys: Sys::Control, reg: 1 }", "Op::WriteSys { sys: Sys::SpLimit, reg: 1 }", 2),
    "writable-constants": ("memory.rs", "(self.rodata, Access::Read)", "(self.rodata, Access::ReadWrite)", 2),
    "executable-data": ("memory.rs", "(self.data, Access::ReadWrite)", "(self.data, Access::Code)", 2),
    "stack-of-neighbour": ("memory.rs", "start + self.stack_size }", "start + self.stack_size + self.unit }"),
    "unchecked-constants": ("memory.rs", " && self.text.apart(self.rodata)", ""),
    "unchecked-size": ("memory.rs", " && check_pow2(self.end - self.start)", ""),
    "region-too-large": ("memory.rs", "range.size() / 8 - 1", "range.size() / 4 - 1"),
    "region-address": ("memory.rs", "range.start / 4 +", "range.start / 8 +", 2),
    "pmp-executable": ("protect.rs", "let x0 = if let Access::Code = access { x } else { 0 };", "let x0 = x;"),
    "pmp-writable": ("protect.rs", "let w0 = if let Access::ReadWrite = access { w } else { 0 };", "let w0 = w;"),
    "pmp-order": ("protect.rs", "[napot(stack), napot(text), napot(rodata)", "[napot(stack), napot(rodata), napot(text)"),
    "pmp-rest-allowed": ("protect.rs", "let last = if deny_rest { NAPOT } else", "let last = if deny_rest { NAPOT | 1 } else"),
    "pmp-rest-open": ("protect.rs", "let last = if deny_rest { NAPOT } else { 0 };", "let last = 0u8;"),
    "pmp-rest-too-small": ("protect.rs", "        0x1fff_ffff\n", "        0x0fff_ffff\n", 2),
    "mpu-executable-data": ("protect.rs", "Access::ReadWrite => 0b011", "Access::ReadWrite => 0b010"),
    "mpu-writable-code": ("protect.rs", "Access::Code => 0b110", "Access::Code => 0b010"),
    "mpu-limit": ("protect.rs", "let last = (range.end - 1) as u32;", "let last = range.end as u32;"),
    "page-writable-code": ("paging.rs", "Some(Access::Code) => EL0 | READ_ONLY,", "Some(Access::Code) => EL0,"),
    "page-executable-data": ("paging.rs", "Some(Access::ReadWrite) => EL0 | NEVER_EXECUTE_EL0 |", "Some(Access::ReadWrite) => EL0 |"),
    "page-executable-kernel": ("paging.rs", "None => NEVER_EXECUTE_EL0 |", "None =>"),
    "page-open-kernel": ("paging.rs", "None => NEVER_EXECUTE_EL0 |", "None => EL0 | NEVER_EXECUTE_EL0 |"),
    "page-as-device": ("paging.rs", "TABLE_OR_PAGE | NORMAL_MEMORY |", "TABLE_OR_PAGE |"),
    "page-executable-devices": ("paging.rs", "VALID | ACCESSED | NEVER_EXECUTE_EL0 |", "VALID | ACCESSED |"),
    "page-table-everywhere": ("paging.rs", "    if index == 0 {\n        table(level3)", "    if index <= 1 {\n        table(level3)"),
    "page-wrong-slot": ("paging.rs", "let address = RAM + PAGE * index;", "let address = RAM + PAGE * (511 - index);"),
    "page-last-forgotten": ("paging.rs", "((range.start - RAM) / PAGE, (range.end - RAM) / PAGE)", "((range.start - RAM) / PAGE, (range.end - 1 - RAM) / PAGE)"),
    "page-beyond-table": ("paging.rs", "range.start <= range.end && range.end <= RAM + ENTRIES * PAGE\n", "range.start <= range.end\n"),
    "page-tcr-size": ("paging.rs", "u64 = 32 | 0x100", "u64 = 31 | 0x100"),
    "page-tcr-second-table": ("paging.rs", "| 0x3000 | 0x80_0000;", "| 0x3000;"),
    "page-tcr-top-byte": ("paging.rs", "| 0x3000 | 0x80_0000;", "| 0x3000 | 0x80_0000 | 0x20_0000_0000;"),
    "page-sctlr-off": ("paging.rs", "u64 = 0x30d0_0800 | 0x1 |", "u64 = 0x30d0_0800 |"),
    "page-sctlr-masking": ("paging.rs", "u64 = 0x30d0_0800 |", "u64 = 0x30d0_0a00 |"),
    "page-mair-swapped": ("paging.rs", "u64 = 0x04 | 0xff00;", "u64 = 0xff | 0x0400;"),
    "page-kernel-unmapped": ("paging.rs", "if access.is_none() && !inside(image) {", "if access.is_none() {"),
    "page-kernel-read-only": ("paging.rs", "None => NEVER_EXECUTE_EL0 |", "None => READ_ONLY | NEVER_EXECUTE_EL0 |"),
    "page-kernel-executes-data": ("paging.rs", "None => NEVER_EXECUTE_EL0 | NEVER_EXECUTE_EL1,", "None => NEVER_EXECUTE_EL0,"),
    "page-kernel-executes-devices": ("paging.rs", "VALID | ACCESSED | NEVER_EXECUTE_EL0 | NEVER_EXECUTE_EL1;", "VALID | ACCESSED | NEVER_EXECUTE_EL0;"),
    "page-tcr-uncached": ("paging.rs", "u64 = 32 | 0x100 | 0x400 |", "u64 = 32 |"),
    "page-sctlr-uncached": ("paging.rs", "u64 = 0x30d0_0800 | 0x1 | 0x4 |", "u64 = 0x30d0_0800 | 0x1 |"),
    "page-not-shareable": ("paging.rs", "INNER_SHAREABLE: u64 = 0x300;", "INNER_SHAREABLE: u64 = 0x0;"),
    "spec-old-stack-open": ("paging.rs", "page_right(after[i], RAM + PAGE * i, None)", "page_right(after[i], RAM + PAGE * i, Some(Access::ReadWrite))"),
    "spec-new-stack-closed": ("paging.rs", "page_right(#[trigger] after[i], RAM + PAGE * i, Some(Access::ReadWrite))", "page_right(#[trigger] after[i], RAM + PAGE * i, None)"),
    "spec-either-limit": ("paging.rs", "leaf_allows(m.leaf, how) && table_allows(m.above, how)", "leaf_allows(m.leaf, how) || table_allows(m.above, how)"),
    "spec-table-moved": ("paging.rs", "level2_right(#[trigger] memory(at.1 + 8 * i), i, at.2)", "level2_right(#[trigger] memory(at.1 + 8 * i), i, at.1)"),
    "unchecked-overlap": ("memory.rs", " && self.kernel.apart(self.data)", ""),
    "unchecked-stacks": ("memory.rs", "\n            && self.kernel.apart(self.stacks)", ""),
    "empty-kernel": ("memory.rs", "self.contexts.start < self.contexts.end && self.contexts.end\n            <= self.kernel.end && self.contexts.start % 16", "self.contexts.start % 16"),
    "misaligned-contexts": ("memory.rs", "\n            <= self.kernel.end && self.contexts.start % 16 == 0", "\n            <= self.kernel.end"),
    "spec-mpu-any-match": ("protect.rs", "#[trigger] words[i].matches(a) && words[i].allows(how)\n}", "(#[trigger] words[i].matches(a) || words[i].allows(how))\n}"),
    "spec-forgotten-neighbours": ("memory.rs", "0 <= other < MAX_TASKS && other != task && #[trigger] l.stack_spec(other).contains(a) ==> !l.task_can_read(task, a) && !l.task_can_write(", "0 <= other < task && #[trigger] l.stack_spec(other).contains(a) ==> !l.task_can_read(task, a) && !l.task_can_write("),
    "phantom-result": ("dispatcher.rs", "result_pending: [false; MAX_TASKS] }, first)", "result_pending: [false, first.index != 1, false, false, false, false, false, false] }, first)"),
    "result-not-owed": ("dispatcher.rs", "!matches!(event, Event::Yield | Event::Sleep(_) | Event::Stop)", "!matches!(event, Event::Yield | Event::Sleep(_) | Event::Stop | Event::Lock(..))"),
    "result-twice": ("dispatcher.rs", "        self.result_pending[task.index] = false;\n", ""),
}


def verify(tree):
    env = dict(os.environ, CARGO_TARGET_DIR=str(tree / "target/verus"), CARGO_BUILD_JOBS="4")
    p = subprocess.run(["cargo", "verus", "focus", "-p", "kernel-core", "--locked"], cwd=tree, env=env,
                       capture_output=True, text=True)
    results = [l for l in (p.stdout + p.stderr).splitlines() if "verification results" in l]
    return p.returncode, results[-1].split("::")[-1].strip() if results else "", p.stderr


def run(name, base):
    file, old, new, *count = MUTANTS[name]
    tree = base / name
    shutil.copytree(ROOT, tree, ignore=lambda d, names: {".git", ".worktrees", "target"} & set(names) if Path(d) == ROOT else set())
    shutil.copytree(ROOT / "target/verus", tree / "target/verus", symlinks=True)
    path = tree / "crates/kernel-core/src" / file
    text = path.read_text()
    if text.count(old) != (count or [1])[0]:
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
    if verify(ROOT)[0]:
        sys.exit("the proofs fail without any planted bug")
    bad = 0
    with tempfile.TemporaryDirectory(prefix="mutants-") as tmp, ThreadPoolExecutor(JOBS) as pool:
        for name, (ok, message) in zip(names, pool.map(lambda n: run(n, Path(tmp)), names)):
            print(f"[{'ok' if ok else 'FAIL'}] {name}: {message}", flush=True)
            bad += not ok
    print(f"mutants: {len(names) - bad}/{len(names)} rejected")
    sys.exit(bad != 0)


main()
