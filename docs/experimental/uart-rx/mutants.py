#!/usr/bin/env python3
"""Plant bugs in uart_rx.rs, one at a time. The proof must reject each.

Needs `verus` on the PATH: `. scripts/env.sh` in the root of the repository.
"""
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SOURCE = (Path(__file__).resolve().parent / "uart_rx.rs").read_text()
READ = """    clear_interrupt(base, Tracked(uart));
    if waiting(base, Tracked(uart)) == 0 {
        return None;
    }
    Some(take(base, Tracked(uart)))
"""
TAKE = "    Some(take(base, Tracked(uart)))\n"
MUTANTS = {
    "clear after seeing the FIFO empty": (READ, """    if waiting(base, Tracked(uart)) == 0 {
        clear_interrupt(base, Tracked(uart));
        return None;
    }
""" + TAKE),
    "never clear": (READ, READ.replace("    clear_interrupt(base, Tracked(uart));\n", "")),
    "take without looking": (READ, READ.replace("""    if waiting(base, Tracked(uart)) == 0 {
        return None;
    }
""", "")),
    "take twice, drop one": (READ, READ.replace(TAKE, "    let _ = take(base, Tracked(uart));\n" + TAKE)),
    "clear the interrupt of another UART": (READ, READ.replace("clear_interrupt(base,", "clear_interrupt(base ^ 0x1000,")),
    "say done at the bound": ("        left = left - 1;\n    }\n    false\n", "        left = left - 1;\n    }\n    true\n"),
}


def verify(text):
    with tempfile.TemporaryDirectory() as d:
        path = Path(d) / "uart_rx.rs"
        path.write_text(text)
        out = subprocess.run(["verus", "--crate-type=lib", path], cwd=d, capture_output=True, text=True)
    done = [l for l in (out.stdout + out.stderr).splitlines() if "verification results" in l]
    # Without this line it did not compile, which says nothing about the proof.
    return done[0].split("::")[1].strip() if done else "DID NOT COMPILE\n" + out.stderr


def check(item):
    name, (old, new) = item
    assert SOURCE.count(old) == 1, name
    return name, verify(SOURCE.replace(old, new))


bad = 0
with ThreadPoolExecutor(4) as pool:
    original = pool.submit(verify, SOURCE)
    results = list(pool.map(check, MUTANTS.items()))
print(f"original: {original.result()}")
bad += not original.result().endswith(" 0 errors")
for name, result in results:
    ok = "verified" in result and not result.endswith(" 0 errors")
    bad += not ok
    print(f"{'rejected' if ok else 'SURVIVED'}: {name}: {result}")
sys.exit(bad != 0)
