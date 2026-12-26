#!/usr/bin/env bash
# Run a firmware ELF in QEMU virt (RV32); exit status comes from the guest.
# Exit status 124 means timeout.
set -euo pipefail

if [ $# -lt 1 ] || [ ! -f "$1" ]; then
    echo "usage: $0 <firmware-elf>" >&2
    exit 2
fi

exec timeout "${QEMU_TIMEOUT:-10}" qemu-system-riscv32 \
    -machine virt -smp 1 -m 16M -bios none \
    -nographic -monitor none -no-reboot \
    -kernel "$1" </dev/null
