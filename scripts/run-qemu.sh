#!/usr/bin/env bash
# Run a firmware ELF in QEMU, on the machine its ELF header calls for; exit status comes from the guest.
# Exit status 124 means timeout. The guest's console reads stdin if QEMU_STDIN is set.
# An rv64 kernel built for S-mode (feature qemu_virt_sbi) gets started by OpenSBI.
# The virt machines have 4 cores, each on a thread of the host, except for S-mode and where noted.
# QEMU_BOOT says how else a kernel gets started. By default QEMU loads the ELF, and enters an
# arm64 one at EL2. `el1` enters it at EL1, on a machine with one core. The others use a Linux
# Image made of it:
#   image   QEMU loads it (arm64)
#   u-boot  U-Boot does, with `booti` (arm64, and rv64 for S-mode)
#   tf-a    TF-A starts U-Boot, and stays at EL3 (arm64)
# OpenSBI, U-Boot and TF-A need scripts/install-boot-firmware.sh. The last two take some seconds more.
# QEMU_CPU=small takes away what RV32 microcontrollers lack, such as S-mode and other cores.
set -euo pipefail

if [ $# -lt 1 ] || [ ! -f "$1" ]; then
    echo "usage: $0 <firmware-elf>" >&2
    exit 2
fi

firmware=${BOOT_FIRMWARE:-$HOME/.local/opt/verus-kernel-boot}
need() {
    [ -f "$firmware/$1" ] || { echo "$0: no $firmware/$1: run scripts/install-boot-firmware.sh" >&2; exit 2; }
}

# ELF class (1 = 32-bit, 2 = 64-bit) and machine number, little-endian.
class=$(od -An -tu1 -j4 -N1 "$1" | tr -d ' ')
machine=$(od -An -tu2 -j18 -N2 "$1" | tr -d ' ')
smp=(-smp 4 -accel tcg,thread=multi)
semihosting=(-semihosting-config enable=on,target=native) # for the exit status
case "$machine:$class" in
    243:1) qemu=(qemu-system-riscv32 -machine virt -m 16M -bios none) ;;
    243:2) qemu=(qemu-system-riscv64 -machine virt -m 16M -bios none)
          # Linked to run after OpenSBI?
          entry=$(od -An -tx8 -j24 -N8 "$1" | tr -d ' ')
          if [ "$entry" = 0000000080200000 ]; then
              machine=sbi
              smp=(-smp 1)
              need opensbi-rv64.bin
              qemu=(qemu-system-riscv64 -machine virt -m 32M -bios "$firmware/opensbi-rv64.bin")
          fi ;;
    183:2) qemu=(qemu-system-aarch64 -machine virt,gic-version=2,virtualization=on -cpu cortex-a53 -m 16M "${semihosting[@]}") ;;
    40:1) qemu=(qemu-system-arm -machine mps2-an505 -cpu cortex-m33 "${semihosting[@]}")
          smp=(-smp 1) ;;
    *) echo "$0: unsupported ELF machine $machine, class $class" >&2; exit 2 ;;
esac

if [ "${QEMU_CPU:-}" = small ]; then
    qemu+=(-cpu rv32i,m=true,a=true,c=true,u=true,pmp=true,zicsr=true,zifencei=true)
    smp=(-smp 1)
fi

kernel=$1
if [ "$machine-${QEMU_BOOT:-}" = 183-el1 ]; then
    qemu+=(-machine virtualization=off) # the last -machine counts
    smp=(-smp 1)
elif [ -n "${QEMU_BOOT:-}" ]; then
    # Other runs may use the same image right now.
    mkdir -p "$1.boot/extlinux"
    llvm-objcopy -O binary "$1" "$1.img.$$"
    mv "$1.img.$$" "$1.boot/Image"
    kernel=$1.boot/Image
    # The last -machine and -m count.
    case "$machine-$QEMU_BOOT" in
        183-image) ;;
        183-u-boot)
            need u-boot-arm64.bin
            qemu+=(-m 256M -bios "$firmware/u-boot-arm64.bin") ;;
        183-tf-a)
            need tf-a-u-boot-arm64.bin
            qemu+=(-machine secure=on -m 1G -bios "$firmware/tf-a-u-boot-arm64.bin") ;;
        sbi-u-boot)
            # Here U-Boot is what QEMU calls the kernel, and finds ours on a disk.
            need u-boot-rv64.bin
            printf 'timeout 1\nlabel kernel\n  kernel /Image\n' >"$1.conf.$$"
            mv "$1.conf.$$" "$1.boot/extlinux/extlinux.conf"
            qemu+=(-m 256M -drive "file=fat:$1.boot,format=raw,if=none,id=boot,readonly=on" -device virtio-blk-device,drive=boot)
            kernel=$firmware/u-boot-rv64.bin ;;
        *) echo "$0: no QEMU_BOOT=$QEMU_BOOT for this kernel" >&2; exit 2 ;;
    esac
fi

[ -n "${QEMU_STDIN:-}" ] || exec </dev/null
exec timeout "${QEMU_TIMEOUT:-10}" "${qemu[@]}" "${smp[@]}" \
    -nographic -monitor none -no-reboot -kernel "$kernel"
