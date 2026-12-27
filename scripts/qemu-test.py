#!/usr/bin/env python3
"""QEMU serial & exit-code test runner for verus-kernel.

Runs a firmware ELF under scripts/run-qemu.sh (or a custom runner), captures
serial output and guest exit status, enforces a timeout, and checks structured
assertions (exit code, required/forbidden patterns, strict ordered sequences
for preemption traces, and match counts). An image that never ends is watched instead.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import select
import signal
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field, replace
from pathlib import Path
from typing import Any, Callable


REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_SUITE = REPO_ROOT / "tests" / "qemu" / "scenarios.json"
DEFAULT_RUNNER = REPO_ROOT / "scripts" / "run-qemu.sh"
DEFAULT_ELF_DIR = (
    REPO_ROOT / "target" / "riscv32imac-unknown-none-elf" / "debug"
)


@dataclass
class Scenario:
    name: str
    image: str = "preemption"
    description: str = ""
    enabled_by_default: bool = True
    expected_exit: int = 0
    timeout: int = 10
    # [pattern, text]: once the output since the last text matches, send the text.
    dialogue: list[list[str]] = field(default_factory=list)
    must_contain: list[str] = field(default_factory=list)
    must_not_contain: list[str] = field(default_factory=list)
    ordered_patterns: list[str] = field(default_factory=list)
    min_matches: dict[str, int] = field(default_factory=dict)
    max_matches: dict[str, int] = field(default_factory=dict)
    # For an image that never ends: {"lines": [...], "seconds": s, "gap": g}. From the first of
    # these lines on, they must come in turn for s seconds, never more than g seconds apart. Then
    # the harness stops the runner. `timeout` is only for the time until the first line.
    watch: dict[str, Any] | None = None
    # Parts of target names. By default the scenario runs only where one is in --elf-dir.
    targets: list[str] = field(default_factory=list)

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> "Scenario":
        return cls(
            name=data["name"],
            image=data.get("image", "preemption"),
            description=data.get("description", ""),
            enabled_by_default=bool(data.get("enabled_by_default", True)),
            expected_exit=int(data.get("expected_exit", 0)),
            timeout=int(data.get("timeout", 10)),
            dialogue=list(data.get("dialogue", [])),
            must_contain=list(data.get("must_contain", [])),
            must_not_contain=list(data.get("must_not_contain", [])),
            ordered_patterns=list(data.get("ordered_patterns", [])),
            min_matches={k: int(v) for k, v in data.get("min_matches", {}).items()},
            max_matches={k: int(v) for k, v in data.get("max_matches", {}).items()},
            watch=data.get("watch"),
            targets=list(data.get("targets", [])),
        )


def check_output(scenario: Scenario, exit_code: int, output: str) -> list[str]:
    """Validate exit code and serial output against scenario assertions."""
    failures: list[str] = []

    if exit_code == 124 and scenario.expected_exit != 124:
        failures.append(f"timed out after {scenario.timeout}s (exit 124)")
    elif exit_code != scenario.expected_exit:
        failures.append(
            f"exit code mismatch: expected {scenario.expected_exit}, got {exit_code}"
        )

    for pattern in scenario.must_contain:
        if not re.search(pattern, output, re.MULTILINE):
            failures.append(f"missing required pattern: {pattern!r}")

    for pattern in scenario.must_not_contain:
        m = re.search(pattern, output, re.MULTILINE)
        if m:
            failures.append(f"matched forbidden pattern {pattern!r}: {m.group(0)!r}")

    cursor = 0
    for idx, pattern in enumerate(scenario.ordered_patterns):
        m = re.search(pattern, output[cursor:], re.MULTILINE)
        if not m:
            failures.append(
                f"ordered pattern #{idx + 1} not found after offset {cursor}: {pattern!r}"
            )
            break
        cursor += m.end()

    for pattern, minimum in scenario.min_matches.items():
        count = len(re.findall(pattern, output, re.MULTILINE))
        if count < minimum:
            failures.append(
                f"pattern {pattern!r} matched {count} times, expected at least {minimum}"
            )

    for pattern, maximum in scenario.max_matches.items():
        count = len(re.findall(pattern, output, re.MULTILINE))
        if count > maximum:
            failures.append(
                f"pattern {pattern!r} matched {count} times, expected at most {maximum}"
            )

    return failures


def watch(scenario: Scenario, elf: Path, runner: Path, timeout: float,
          clock: Callable[[], float] = time.monotonic) -> tuple[bool, float, int, str, list[str]]:
    """Run an image that never ends. Only the harness ends it, so whatever else does is a failure.

    It passes with the first watched line that comes `seconds` or more after the first one, if no
    `gap` was longer. So the watch never ends in a silence."""
    lines, seconds, gap = scenario.watch["lines"], scenario.watch["seconds"], scenario.watch["gap"]
    env = dict(os.environ, QEMU_TIMEOUT=str(int(timeout + seconds) + 60))  # so that it does not end by itself
    start = clock()
    proc = subprocess.Popen([str(runner), str(elf)], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, env=env, start_new_session=True)
    raw, rest, turn, failures = b"", b"", 0, []
    first = last = None

    while not failures and (first is None or last < first + seconds):
        now = clock()
        limit = start + timeout if first is None else last + gap
        if now >= limit:
            failures.append(f"none of the watched lines within {timeout}s" if first is None else
                            f"nothing for {gap}s, {last - first:.1f}s after the first watched line")
        elif select.select([proc.stdout], [], [], limit - now)[0]:
            chunk = os.read(proc.stdout.fileno(), 65536)
            if not chunk:
                try:
                    failures.append(f"ended by itself with exit code {proc.wait(timeout=5)}")
                except subprocess.TimeoutExpired:
                    failures.append("closed its output, but goes on")
            raw += chunk
            now = clock()  # this may run late, so the gap may be over
            *complete, rest = (rest + chunk).split(b"\n")
            for line in complete:
                text = line.decode("utf-8", errors="replace").rstrip("\r")
                if text not in lines or failures:
                    continue
                if text != lines[turn % len(lines)]:
                    failures.append(f"watched line #{turn + 1} is {text!r}, expected {lines[turn % len(lines)]!r}")
                elif now >= limit:
                    failures.append(f"nothing for {gap}s before watched line #{turn + 1}" if last is not None else
                                    f"none of the watched lines within {timeout}s")
                turn += 1
                last = now
                limit = now + gap
                first = last if first is None else first
    if not failures and proc.poll() is not None:
        failures.append(f"ended by itself with exit code {proc.returncode}")
    try:
        os.killpg(proc.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    proc.wait()
    # What came last. A process outside of the group could keep the pipe open, so do not wait for the end.
    while select.select([proc.stdout], [], [], 0)[0] and (chunk := os.read(proc.stdout.fileno(), 65536)):
        raw += chunk
    proc.stdout.close()
    output = raw.decode("utf-8", errors="replace")
    failures += check_output(scenario, scenario.expected_exit, output)
    return (not failures, clock() - start, 0, output, failures)


def run_scenario(
    scenario: Scenario,
    elf: Path,
    runner: Path,
    timeout_override: int | None = None,
) -> tuple[bool, float, int, str, list[str]]:
    timeout = timeout_override if timeout_override is not None else scenario.timeout
    if scenario.watch:
        return watch(scenario, elf, runner, timeout)
    env = os.environ.copy()
    env["QEMU_TIMEOUT"] = str(timeout)
    if scenario.dialogue:
        env["QEMU_STDIN"] = "1"

    start = time.monotonic()
    # The output goes through one pipe, so its order is that of the guest.
    proc = subprocess.Popen(
        [str(runner), str(elf)],
        stdin=subprocess.PIPE if scenario.dialogue else subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        env=env,
        start_new_session=True,  # so that the watchdog reaches QEMU too
    )
    expired = threading.Event()

    def give_up() -> None:
        expired.set()
        os.killpg(proc.pid, signal.SIGKILL)

    # Safety net above QEMU_TIMEOUT in case the runner hangs.
    watchdog = threading.Timer(timeout + 5, give_up)
    watchdog.start()
    raw, seen, todo = b"", 0, list(scenario.dialogue)
    try:
        while chunk := os.read(proc.stdout.fileno(), 65536):
            raw += chunk
            while todo and (m := re.search(todo[0][0].encode(), raw[seen:])):
                seen += m.end()
                try:
                    proc.stdin.write(todo.pop(0)[1].encode())
                    proc.stdin.flush()
                except BrokenPipeError:
                    todo.clear()  # the guest is gone; the checks below say why
        exit_code = proc.wait()
    finally:
        watchdog.cancel()
        proc.stdout.close()
        if proc.stdin:
            try:
                proc.stdin.close()
            except BrokenPipeError:
                pass
    if expired.is_set():
        exit_code = 124
    output = raw.decode("utf-8", errors="replace")
    elapsed = time.monotonic() - start

    effective = Scenario(
        name=scenario.name,
        description=scenario.description,
        enabled_by_default=scenario.enabled_by_default,
        expected_exit=scenario.expected_exit,
        timeout=timeout,
        must_contain=scenario.must_contain,
        must_not_contain=scenario.must_not_contain,
        ordered_patterns=scenario.ordered_patterns,
        min_matches=scenario.min_matches,
        max_matches=scenario.max_matches,
    )
    failures = check_output(effective, exit_code, output)
    if expired.is_set():
        failures.append("the runner did not end by itself, and was killed")
    return (len(failures) == 0, elapsed, exit_code, output, failures)


def load_suite(path: Path) -> list[Scenario]:
    raw = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(raw, list):
        raise ValueError(f"{path}: expected a JSON list of scenarios")
    suite = [Scenario.from_dict(item) for item in raw]
    if any(scenario.expected_exit == 124 for scenario in suite):
        raise ValueError(f"{path}: 124 does not tell why a runner ended. Use `watch` for an image that never ends")
    return suite


def run_self_test() -> int:
    """Verify the harness rejects bad exit codes, timeouts, panics, and bad order."""
    print("== qemu-test self-test ==")
    with tempfile.TemporaryDirectory(prefix="qemu-test-self-") as tmpdir:
        tmp = Path(tmpdir)
        fake_elf = tmp / "fake.elf"
        fake_elf.write_bytes(b"ELF")

        def make_runner(name: str, body: str) -> Path:
            script = tmp / name
            script.write_text("#!/usr/bin/env bash\n" + body + "\n", encoding="utf-8")
            script.chmod(0o755)
            return script

        preempt = Scenario(
            name="self-preempt",
            expected_exit=0,
            timeout=2,
            must_contain=[r"verus-kernel: boot ok", r"preemption: pass"],
            must_not_contain=[r"PANIC:"],
            ordered_patterns=[
                r"task:low start",
                r"task:high start",
                r"task:low resume",
                r"preemption: pass",
            ],
            min_matches={r"tick": 2},
            max_matches={r"task:high start": 1},
        )

        cases: list[tuple[str, str, bool, str]] = [
            (
                "valid preemption trace passes",
                "printf 'verus-kernel: boot ok\\ntask:low start\\ntick\\ntask:high start\\ntick\\ntask:low resume\\npreemption: pass\\n'\nexit 0",
                True,
                "",
            ),
            (
                "wrong exit code fails",
                "printf 'verus-kernel: boot ok\\ntask:low start\\ntick\\ntask:high start\\ntick\\ntask:low resume\\npreemption: pass\\n'\nexit 2",
                False,
                "exit code mismatch",
            ),
            (
                "timeout (124) fails",
                "printf 'verus-kernel: boot ok\\n'\nexit 124",
                False,
                "timed out",
            ),
            (
                "panic marker fails",
                "printf 'verus-kernel: boot ok\\ntask:low start\\ntick\\ntask:high start\\ntick\\ntask:low resume\\nPANIC: oops\\npreemption: pass\\n'\nexit 0",
                False,
                "forbidden pattern",
            ),
            (
                "out-of-order preemption fails",
                "printf 'verus-kernel: boot ok\\ntask:high start\\ntick\\ntask:low start\\ntick\\ntask:low resume\\npreemption: pass\\n'\nexit 0",
                False,
                "ordered pattern #2",
            ),
            (
                "insufficient ticks fails",
                "printf 'verus-kernel: boot ok\\ntask:low start\\ntick\\ntask:high start\\ntask:low resume\\npreemption: pass\\n'\nexit 0",
                False,
                "expected at least 2",
            ),
            (
                "too many high-task starts fails",
                "printf 'verus-kernel: boot ok\\ntask:low start\\ntick\\ntask:high start\\ntask:high start\\ntick\\ntask:low resume\\npreemption: pass\\n'\nexit 0",
                False,
                "expected at most 1",
            ),
        ]

        echo = Scenario(
            name="self-dialogue",
            timeout=2,
            dialogue=[["ready", "a\n"], ["got a", "b\n"]],
            ordered_patterns=["got a", "got b"],
        )
        talk = "echo ready; read x; echo got $x; read -t 0.2 y && echo got $y"
        hang = Scenario(name="self-hang", timeout=-4)
        crash = Scenario(name="self-crash")
        pairs = "for i in 1 2 3 4; do echo on; echo off; done; "
        blink = "while :; do echo on; sleep 0.1; echo off; sleep 0.1; done"
        endless = Scenario(name="self-watch", timeout=3, must_not_contain=["PANIC"],
                           watch={"lines": ["on", "off"], "seconds": 1, "gap": 0.6})
        limited = replace(endless, max_matches={"on": 9})
        jobs = [
            (limited, "output without pauses fails", "while :; do echo on; echo off; sleep 0.01; done", False, "expected at most"),
            (hang, "hung child of the runner is killed", "sleep 60 & wait", False, "timed out"),
            (crash, "crash is not a timeout", "kill -SEGV $$", False, "exit code mismatch"),
            (endless, "steady output passes", blink, True, ""),
            (endless, "steady output after slow loading passes", "sleep 1.5; " + blink, True, ""),
            (endless, "late first line is within the runner's own limit", f"timeout $QEMU_TIMEOUT bash -c 'sleep 2.5; {blink}'", True, ""),
            (endless, "early end fails", pairs + "exit 124", False, "ended by itself"),
            (endless, "early end after slow loading fails", "sleep 1.5; " + pairs + "exit 124", False, "ended by itself"),
            (endless, "silence fails", pairs + "sleep 0.8; exit 124", False, "nothing for"),
            (endless, "stall after a pair fails", "echo on; echo off; sleep 60", False, "nothing for"),
            (endless, "silence up to the end of the window fails", "echo on; sleep 0.4; echo off; sleep 60", False, "nothing for"),
            (endless, "wrong first line fails", "echo off; " + blink, False, "expected 'on'"),
            (endless, "closed output fails", pairs + "exec >&- 2>&-; sleep 60", False, "closed its output"),
            (endless, "hung runner fails", pairs + "sleep 60", False, "nothing for"),
            (endless, "same line twice fails", pairs + "echo on; sleep 0.1; echo on; sleep 60", False, "expected 'off'"),
            (endless, "runner without output fails", "sleep 60", False, "none of the watched lines"),
            (endless, "panic before the first line fails", "echo PANIC; " + blink, False, "forbidden pattern"),
            (endless, "panic without the end of its line fails", "for i in 1 2 3 4; do echo on; sleep 0.1; echo off; sleep 0.1; done; echo on; printf PANIC; sleep 60", False, "forbidden pattern"),
            *((preempt, *case) for case in cases),
            (echo, "dialogue is sent on cue", talk, True, ""),
            (echo, "missing cue sends nothing", talk.replace("got $x", "lost"), False, "'got a'"),
        ]

        all_ok = True
        for idx, (scenario, label, body, expect_pass, expect_err) in enumerate(jobs):
            runner = make_runner(f"runner_{idx}.sh", body)
            ok, _, _, _, failures = run_scenario(scenario, fake_elf, runner)
            err_text = "; ".join(failures)
            passed = (ok == expect_pass) and (expect_pass or expect_err in err_text)
            status = "PASS" if passed else "FAIL"
            print(f"  [{status}] {label}")
            if not passed:
                print(
                    f"         expected ok={expect_pass} ({expect_err!r}), got ok={ok} ({err_text!r})"
                )
                all_ok = False

        # The harness itself wakes up late, after both the gap and the window have ended.
        late = tmp / "late"
        for label, body, why in (
            ("late harness does not miss silence", f"echo on; sleep 0.2; touch {late}; sleep 60", "nothing for"),
            ("late harness does not take a late line for steady output", f"echo on; sleep 0.2; touch {late}; echo off; sleep 60", "nothing for"),
            ("late harness does not take a late first line for one in time", f"touch {late}; {blink}", "none of the watched lines"),
        ):
            late.unlink(missing_ok=True)
            runner = make_runner("late.sh", body)
            ok, _, _, _, failures = watch(endless, fake_elf, runner, 3, lambda: time.monotonic() + 100 * late.exists())
            passed = not ok and why in "; ".join(failures)
            print(f"  [{'PASS' if passed else 'FAIL'}] {label}")
            all_ok = all_ok and passed

    return 0 if all_ok else 1


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="QEMU test runner for verus-kernel")
    parser.add_argument("--suite", type=Path, default=DEFAULT_SUITE)
    parser.add_argument("--runner", type=Path, default=DEFAULT_RUNNER)
    parser.add_argument("--elf-dir", type=Path, default=DEFAULT_ELF_DIR, help="Directory with one ELF per image")
    parser.add_argument("--elf", type=Path, help="Run this ELF for every selected scenario")
    parser.add_argument("--scenario", action="append", dest="scenarios")
    parser.add_argument("--timeout", type=int, default=None)
    parser.add_argument("--jobs", type=int, default=4, help="Scenarios at the same time; 1 for a board")
    parser.add_argument("--list", action="store_true", help="List available scenarios")
    parser.add_argument("--self-test", action="store_true", help="Run harness self-tests")
    args = parser.parse_args(argv)

    if args.self_test:
        return run_self_test()

    suite = load_suite(args.suite)
    if args.list:
        for sc in suite:
            tag = "default" if sc.enabled_by_default else "opt-in"
            print(f"{sc.name:16s} [{tag:7s}] {sc.description}")
        return 0

    by_name = {sc.name: sc for sc in suite}
    if args.scenarios:
        missing = [name for name in args.scenarios if name not in by_name]
        if missing:
            print(f"error: unknown scenario(s): {', '.join(missing)}", file=sys.stderr)
            return 2
        selected = [by_name[name] for name in args.scenarios]
    else:
        here = str(args.elf or args.elf_dir)
        selected = []
        for sc in suite:
            if sc.enabled_by_default and sc.targets and not any(t in here for t in sc.targets):
                print(f"[SKIP] {sc.name} (only for {', '.join(sc.targets)})")
            elif sc.enabled_by_default:
                selected.append(sc)

    if not selected:
        print("error: no scenarios selected", file=sys.stderr)
        return 2

    elfs = [args.elf or args.elf_dir / sc.image for sc in selected]
    for elf in elfs:
        if not elf.is_file():
            print(f"error: firmware ELF not found: {elf}", file=sys.stderr)
            return 2

    # Mostly waiting for guest time, so a few at once are cheap.
    with ThreadPoolExecutor(args.jobs) as pool:
        results = list(
            pool.map(lambda j: run_scenario(j[0], j[1], args.runner, args.timeout), zip(selected, elfs))
        )

    failed = 0
    for sc, (ok, elapsed, exit_code, output, failures) in zip(selected, results):
        tag = "PASS" if ok else "FAIL"
        print(f"[{tag}] {sc.name} ({elapsed:.2f}s, exit={exit_code})")
        if not ok:
            failed += 1
            for f in failures:
                print(f"  - {f}")
            print("  --- serial output ---")
            for line in output.splitlines() or ["<empty>"]:
                print(f"  | {line}")
            print("  ---------------------")

    total = len(selected)
    print(f"qemu-test: {total - failed}/{total} passed")
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
