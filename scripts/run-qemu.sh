#!/usr/bin/env bash
# Run a firmware ELF in QEMU, on the machine its ELF header calls for; exit status comes from the guest.
# Exit status 124 means timeout.
set -euo pipefail

if [ $# -lt 1 ] || [ ! -f "$1" ]; then
    echo "usage: $0 <firmware-elf>" >&2
    exit 2
fi

# ELF class (1 = 32-bit, 2 = 64-bit) and machine number, little-endian.
class=$(od -An -tu1 -j4 -N1 "$1" | tr -d ' ')
machine=$(od -An -tu2 -j18 -N2 "$1" | tr -d ' ')
case "$machine:$class" in
    243:1) qemu=(qemu-system-riscv32 -machine virt -m 16M -bios none) ;;
    243:2) qemu=(qemu-system-riscv64 -machine virt -m 16M -bios none) ;;
    *) echo "$0: unsupported ELF machine $machine, class $class" >&2; exit 2 ;;
esac

exec timeout "${QEMU_TIMEOUT:-10}" "${qemu[@]}" -smp 1 \
    -nographic -monitor none -no-reboot -kernel "$1" </dev/null
