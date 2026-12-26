#!/usr/bin/env bash
# Run a firmware ELF in QEMU, on the machine its ELF header calls for; exit status comes from the guest.
# Exit status 124 means timeout. The guest's console reads stdin if QEMU_STDIN is set.
# QEMU_CPU=small takes away what RV32 microcontrollers lack, such as S-mode.
set -euo pipefail

if [ $# -lt 1 ] || [ ! -f "$1" ]; then
    echo "usage: $0 <firmware-elf>" >&2
    exit 2
fi

# ELF class (1 = 32-bit, 2 = 64-bit) and machine number, little-endian.
class=$(od -An -tu1 -j4 -N1 "$1" | tr -d ' ')
machine=$(od -An -tu2 -j18 -N2 "$1" | tr -d ' ')
semihosting=(-semihosting-config enable=on,target=native) # for the exit status
case "$machine:$class" in
    243:1) qemu=(qemu-system-riscv32 -machine virt -m 16M -bios none) ;;
    243:2) qemu=(qemu-system-riscv64 -machine virt -m 16M -bios none) ;;
    183:2) qemu=(qemu-system-aarch64 -machine virt,gic-version=2 -cpu cortex-a53 -m 16M "${semihosting[@]}") ;;
    40:1) qemu=(qemu-system-arm -machine mps2-an505 -cpu cortex-m33 "${semihosting[@]}") ;;
    *) echo "$0: unsupported ELF machine $machine, class $class" >&2; exit 2 ;;
esac

if [ "${QEMU_CPU:-}" = small ]; then
    qemu+=(-cpu rv32i,m=true,a=true,c=true,u=true,pmp=true,zicsr=true,zifencei=true)
fi

[ -n "${QEMU_STDIN:-}" ] || exec </dev/null
exec timeout "${QEMU_TIMEOUT:-10}" "${qemu[@]}" -smp 1 \
    -nographic -monitor none -no-reboot -kernel "$1"
