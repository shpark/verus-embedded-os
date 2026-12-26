#!/usr/bin/env bash
# Merge gate: proof-escape scan, verification, firmware build, QEMU smoke test.
# Verification and firmware run in parallel, in separate target dirs so that
# they do not wait on each other's cargo lock.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/env.sh

escapes() {
    if grep -rnE '\b(assume|admit)[[:space:]]*\(|\baxiom\b|external_body|external_fn_specification|assume_specification|verifier::external|verifier\(external|exec_allows_no_decreases_clause' crates/kernel-core/src; then
        echo "FAIL: kernel-core must not contain proof escapes"; return 1
    fi
}

verify() {
    # Force a rerun: a cached build prints no verification result.
    touch crates/kernel-core/src/lib.rs
    local out
    out=$(CARGO_TARGET_DIR=target/verus cargo verus verify -p kernel-core --locked 2>&1) || { echo "$out"; return 1; }
    grep 'verification results' <<<"$out" || { echo "$out"; echo "FAIL: nothing was verified"; return 1; }
}

# The verifier's own ban on proof escapes. It cannot be applied to vstd, so it is a run of its own.
strict() {
    touch crates/kernel-core/src/lib.rs
    local out
    out=$(CARGO_TARGET_DIR=target/verus-strict cargo verus focus -p kernel-core --locked -- --no-cheating 2>&1) || { echo "$out"; return 1; }
    grep 'verification results' <<<"$out" || { echo "$out"; echo "FAIL: nothing was verified"; return 1; }
}

targets=(riscv32imac-unknown-none-elf riscv64imac-unknown-none-elf
    aarch64-unknown-none-softfloat thumbv8m.main-none-eabi)

# Variables of the kernel must not be where tasks can write.
kernel_data() {
    local bad
    bad=$(llvm-nm -n "$1" | sed -n '/ __app_start$/,/ __app_end$/p' | grep -E '8firmware|11kernel_core') || return 0
    echo "FAIL: $1: kernel variables outside of .bss.kernel:"; echo "$bad"; return 1
}

test_target() {
    local profile
    for profile in debug release; do
        scripts/qemu-test.py --elf-dir "target/$1/$profile" || return 1
        # The machine of thumbv8m has one core.
        [[ $1 = thumb* ]] || scripts/qemu-test.py --suite tests/qemu/smp.json --elf-dir "target/$1/$profile" || return 1
    done
}

# Build every target in one cargo run, then test them in parallel. Both profiles
# are tested: optimization can expose mistakes in assembly and volatile accesses.
firmware() {
    local b t rc=0 pids=()
    qemu-system-riscv64 --version | head -1
    cargo build -q -p firmware --locked "${targets[@]/#/--target=}" || return 1
    cargo build -q -p firmware --locked --release "${targets[@]/#/--target=}" || return 1
    # Boards only get built here. To test on one, see tests/qemu/README.md.
    cargo build -q -p firmware --locked --features esp32c6 --target "${targets[0]}" --target-dir target/esp32c6 || return 1
    kernel_data "target/esp32c6/${targets[0]}/debug/stress" || return 1
    for b in pico2 pico2-flash pico2-usb; do
        cargo build -q -p firmware --locked --features "$b" --target "${targets[0]}" --target thumbv8m.main-none-eabi \
            --target-dir "target/$b" || return 1
        kernel_data "target/$b/${targets[0]}/debug/stress" || return 1
        kernel_data "target/$b/thumbv8m.main-none-eabi/debug/stress" || return 1
    done
    # The only image with the feature `clock`.
    cargo build -q -p firmware --locked --features esp32c6,clock --bin latency --target "${targets[0]}" \
        --target-dir target/latency-esp32c6 || return 1
    cargo build -q -p firmware --locked --features pico2-usb,clock --bin latency --target "${targets[0]}" \
        --target thumbv8m.main-none-eabi --target-dir target/latency-pico2 || return 1
    # RV64 again, in S-mode under OpenSBI.
    local sbi=target/qemu_virt_sbi/${targets[1]}
    cargo build -q -p firmware --locked --features qemu_virt_sbi --target "${targets[1]}" --target-dir target/qemu_virt_sbi || return 1
    cargo build -q -p firmware --locked --release --features qemu_virt_sbi --target "${targets[1]}" --target-dir target/qemu_virt_sbi || return 1
    kernel_data "$sbi/debug/stress" || return 1
    kernel_data "$sbi/release/stress" || return 1
    for t in "${targets[@]}"; do
        kernel_data "target/$t/debug/stress" || return 1
        kernel_data "target/$t/release/stress" || return 1
        test_target "$t" >"$logs/$t" 2>&1 & pids+=($!)
    done
    # The only run of the sample that never ends.
    scripts/qemu-test.py --elf-dir "target/${targets[0]}/debug" --scenario blinky || rc=1
    # A core like those of microcontrollers.
    targets+=(small-rv32)
    QEMU_CPU=small scripts/qemu-test.py --elf-dir "target/${targets[0]}/debug" >"$logs/small-rv32" 2>&1 & pids+=($!)
    # The standard ways to boot: name, ELFs, firmware, QEMU_BOOT.
    local arm64="target/${targets[2]}/debug" boot name elfs needs how
    for boot in "arm64-el1 $arm64 - el1" "arm64-el1-release ${arm64%debug}release - el1" "arm64-image $arm64 - image" "arm64-u-boot $arm64 u-boot-arm64.bin u-boot" \
        "arm64-tf-a $arm64 tf-a-u-boot-arm64.bin tf-a" "rv64-sbi $sbi/debug opensbi-rv64.bin" \
        "rv64-sbi-release $sbi/release opensbi-rv64.bin" "rv64-u-boot $sbi/debug u-boot-rv64.bin u-boot"; do
        read -r name elfs needs how <<<"$boot"
        targets+=("$name")
        if [ "$needs" != - ] && [ ! -f "$BOOT_FIRMWARE/$needs" ]; then
            echo "SKIPPED: needs scripts/install-boot-firmware.sh" >"$logs/$name" & pids+=($!)
            continue
        fi
        # The firmware takes its time before the kernel starts.
        { QEMU_BOOT=$how scripts/qemu-test.py ${how:+--timeout 20} --elf-dir "$elfs" &&
            case $name in
                # Kernels for S-mode, or entered at EL1, run on one core.
                rv64-* | arm64-el1*) ;;
                *) QEMU_BOOT=$how scripts/qemu-test.py --timeout 30 --suite tests/qemu/smp.json --elf-dir "$elfs" ;;
            esac
        } >"$logs/$name" 2>&1 & pids+=($!)
    done
    for t in "${!targets[@]}"; do
        wait "${pids[$t]}" || rc=1
        echo "-- ${targets[$t]}"; cat "$logs/${targets[$t]}"
    done
    return $rc
}

harness() {
    scripts/qemu-test.py --self-test || return 1
    rustc --edition 2021 --test -o "$logs/crash-test" tests/crash.rs && "$logs/crash-test" -q
}

# The USB console of the Pico 2, against a model of the controller.
usb() { scripts/usb-test.sh; }

logs=$(mktemp -d); trap 'rm -rf "$logs"' EXIT
steps=(escapes harness usb verify strict firmware); pids=()
for s in "${steps[@]}"; do "$s" >"$logs/$s" 2>&1 & pids+=($!); done
rc=0
for i in "${!steps[@]}"; do
    if wait "${pids[$i]}"; then r=ok; else r=FAILED; rc=1; fi
    echo "== ${steps[$i]}: $r"; cat "$logs/${steps[$i]}"
done
if [ $rc = 0 ]; then echo "ALL CHECKS PASSED"; else echo "CHECKS FAILED"; fi
exit $rc
