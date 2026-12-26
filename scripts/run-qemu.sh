#!/usr/bin/env bash
# Run a firmware ELF; the exit status comes from the guest. 124 means timeout.
set -euo pipefail
exec timeout "${QEMU_TIMEOUT:-10}" qemu-system-riscv32 \
    -machine virt -smp 1 -m 16M -bios none -nographic -no-reboot -kernel "$1" </dev/null
