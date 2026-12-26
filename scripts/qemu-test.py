#!/usr/bin/env python3
"""QEMU serial & exit-code test runner for verus-kernel.

Runs a firmware ELF under scripts/run-qemu.sh (or a custom runner), captures
serial output and guest exit status, enforces a timeout, and checks structured
assertions (exit code, required/forbidden patterns, strict ordered sequences
for preemption traces, and match counts).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any


REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_SUITE = REPO_ROOT / "tests" / "qemu" / "scenarios.json"
DEFAULT_RUNNER = REPO_ROOT / "scripts" / "run-qemu.sh"
DEFAULT_ELF_DIR = (
    REPO_ROOT / "target" / "riscv32imac-unknown-none-elf" / "debug"
)


@dataclass
class Scenario:
    name: str
    image: str = "m1"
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

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> "Scenario":
        return cls(
            name=data["name"],
            image=data.get("image", "m1"),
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


def run_scenario(
    scenario: Scenario,
    elf: Path,
    runner: Path,
    timeout_override: int | None = None,
) -> tuple[bool, float, int, str, list[str]]:
    timeout = timeout_override if timeout_override is not None else scenario.timeout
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

    # Safety net slightly above QEMU_TIMEOUT in case the runner hangs.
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
    # Where the timeout is the expected end, 124 alone does not show that it was reached.
    if expired.is_set():
        failures.append("the runner did not end by itself, and was killed")
    elif exit_code == 124 and elapsed < timeout:
        failures.append(f"exit 124 after {elapsed:.1f}s, before the timeout of {timeout}s")
    return (len(failures) == 0, elapsed, exit_code, output, failures)


def load_suite(path: Path) -> list[Scenario]:
    raw = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(raw, list):
        raise ValueError(f"{path}: expected a JSON list of scenarios")
    return [Scenario.from_dict(item) for item in raw]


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
            must_contain=[r"verus-kernel: boot ok", r"m1: pass"],
            must_not_contain=[r"PANIC:"],
            ordered_patterns=[
                r"task:low start",
                r"task:high start",
                r"task:low resume",
                r"m1: pass",
            ],
            min_matches={r"tick": 2},
            max_matches={r"task:high start": 1},
        )

        cases: list[tuple[str, str, bool, str]] = [
            (
                "valid preemption trace passes",
                "printf 'verus-kernel: boot ok\\ntask:low start\\ntick\\ntask:high start\\ntick\\ntask:low resume\\nm1: pass\\n'\nexit 0",
                True,
                "",
            ),
            (
                "wrong exit code fails",
                "printf 'verus-kernel: boot ok\\ntask:low start\\ntick\\ntask:high start\\ntick\\ntask:low resume\\nm1: pass\\n'\nexit 2",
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
                "printf 'verus-kernel: boot ok\\ntask:low start\\ntick\\ntask:high start\\ntick\\ntask:low resume\\nPANIC: oops\\nm1: pass\\n'\nexit 0",
                False,
                "forbidden pattern",
            ),
            (
                "out-of-order preemption fails",
                "printf 'verus-kernel: boot ok\\ntask:high start\\ntick\\ntask:low start\\ntick\\ntask:low resume\\nm1: pass\\n'\nexit 0",
                False,
                "ordered pattern #2",
            ),
            (
                "insufficient ticks fails",
                "printf 'verus-kernel: boot ok\\ntask:low start\\ntick\\ntask:high start\\ntask:low resume\\nm1: pass\\n'\nexit 0",
                False,
                "expected at least 2",
            ),
            (
                "too many high-task starts fails",
                "printf 'verus-kernel: boot ok\\ntask:low start\\ntick\\ntask:high start\\ntask:high start\\ntick\\ntask:low resume\\nm1: pass\\n'\nexit 0",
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
        endless = Scenario(name="self-endless", expected_exit=124, timeout=1, must_contain=[r"(on\noff\n){4}"])
        blink = "for i in 1 2 3 4; do echo on; sleep 0.1; echo off; sleep 0.1; done; "
        killed = Scenario(name="self-killed", expected_exit=124, timeout=-4)
        jobs = [
            (hang, "hung child of the runner is killed", "sleep 60 & wait", False, "timed out"),
            (crash, "crash is not a timeout", "kill -SEGV $$", False, "exit code mismatch"),
            (endless, "expected timeout passes", blink + "sleep 0.4; exit 124", True, ""),
            (endless, "end instead of the expected timeout fails", blink, False, "exit code mismatch"),
            (endless, "expected timeout too early fails", blink + "exit 124", False, "before the timeout"),
            (endless, "guest that stalls until the timeout fails", "echo on; echo off; echo on; sleep 1; exit 124", False, "missing required"),
            (killed, "hung runner is no expected timeout", "sleep 60", False, "was killed"),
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
        selected = [sc for sc in suite if sc.enabled_by_default]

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
