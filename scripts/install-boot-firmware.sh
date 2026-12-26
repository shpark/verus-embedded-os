#!/usr/bin/env bash
# Get the firmware that scripts/run-qemu.sh can boot the kernel with: U-Boot as built by
# Debian, and TF-A built from source with that U-Boot as its last stage.
# Needs dpkg-deb, make, a host C compiler with the OpenSSL headers, and aarch64-linux-gnu-gcc.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/env.sh
UBOOT_SHA1=00c01b38c4f68ee57e9042d41a71818297fe6d51 # u-boot-qemu 2025.01-3+deb13u1; the name of the file on the server
UBOOT_SHA256=a3751b5d36a411457b2e7a2834cdce0e5d40493e6588a65d51c5603740a0c71c
TFA_TAG=v2.12.0
TFA_COMMIT=4ec2948fe3f65dba2f19e691e702f7de2949179c
work=$(mktemp -d -p "${BUILD_DIR:-/var/tmp}"); trap 'rm -rf "$work"' EXIT
mkdir -p "$BOOT_FIRMWARE"

curl -fsSLo "$work/u-boot.deb" "https://snapshot.debian.org/file/$UBOOT_SHA1"
echo "$UBOOT_SHA256  $work/u-boot.deb" | sha256sum -c
dpkg-deb -x "$work/u-boot.deb" "$work/u-boot"
uboot="$work/u-boot/usr/lib/u-boot/qemu_arm64/u-boot.bin"

git clone -q --depth 1 --branch "$TFA_TAG" https://github.com/ARM-software/arm-trusted-firmware "$work/tf-a" 2>/dev/null
[ "$(git -C "$work/tf-a" rev-parse HEAD)" = "$TFA_COMMIT" ] || { echo "$0: $TFA_TAG has moved" >&2; exit 1; }
make -s -C "$work/tf-a" CROSS_COMPILE=aarch64-linux-gnu- PLAT=qemu DEBUG=0 \
    QEMU_USE_GIC_DRIVER=QEMU_GICV2 BL33="$uboot" all fip >"$work/log" 2>&1 || { tail -30 "$work/log" >&2; exit 1; }

cp "$uboot" "$BOOT_FIRMWARE/u-boot-arm64.bin"
cp "$work/tf-a/build/qemu/release/qemu_fw.bios" "$BOOT_FIRMWARE/tf-a-u-boot-arm64.bin"
ls -l "$BOOT_FIRMWARE"
