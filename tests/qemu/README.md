# QEMU Test Harness

`scripts/qemu-test.py` runs RV32 firmware images via `scripts/run-qemu.sh` and
validates guest exit codes, timeouts, forbidden markers (e.g. `PANIC:`), and
ordered serial trace patterns.

## Usage

```bash
# Verify the harness itself (negative and positive tests without QEMU):
scripts/qemu-test.py --self-test

# List defined scenarios:
scripts/qemu-test.py --list

# Run default enabled scenarios against the built debug firmware:
scripts/qemu-test.py

# Run a specific scenario or ELF with a custom timeout:
scripts/qemu-test.py --scenario m1-preempt --elf path/to/firmware --timeout 15
```

## Proposed M1 serial markers

To keep the QEMU assertions decoupled from exact log formatting, M1 scenarios
look for concise markers on UART:

- `m1-preempt`:
  1. `verus-kernel: boot ok`
  2. `task:low start`
  3. `task:high run` (timer tick preempts low-priority task)
  4. `task:low resume` (low-priority task resumes after high-priority yields/sleeps/finishes)
  5. `m1: pass`, followed by QEMU finisher exit `0`

- `m1-sleep-wake`:
  1. `verus-kernel: boot ok`
  2. `task:high sleep`
  3. `task:low run`
  4. `task:high wake`
  5. `m1: pass`, followed by QEMU finisher exit `0`

Once M1 firmware lands on `main`, flip `enabled_by_default` for `m1-preempt` in
`tests/qemu/scenarios.json` and invoke `scripts/qemu-test.py` from `scripts/check.sh`.
