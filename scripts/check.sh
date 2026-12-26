#!/usr/bin/env bash
# Merge gate: proof-escape scan, verification, firmware build, QEMU smoke test.
# Verification and firmware run in parallel, in separate target dirs so that
# they do not wait on each other's cargo lock.
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/env.sh

escapes() {
    if grep -rnE '\b(assume|admit)[[:space:]]*\(|external_body|external_fn_specification|assume_specification|verifier::external|verifier\(external|exec_allows_no_decreases_clause' crates/kernel-core/src; then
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

firmware() {
    local out
    cargo build -q -p firmware --target riscv32imac-unknown-none-elf --locked || return 1
    out=$(scripts/run-qemu.sh target/riscv32imac-unknown-none-elf/debug/firmware) || { echo "$out"; echo "FAIL: QEMU"; return 1; }
    echo "$out"
    grep -q 'verus-kernel: boot ok' <<<"$out" || { echo "FAIL: no boot message"; return 1; }
    grep -q 'verus-kernel: context switch ok' <<<"$out" || { echo "FAIL: context switch self-test"; return 1; }
}

logs=$(mktemp -d); trap 'rm -rf "$logs"' EXIT
steps=(escapes verify firmware); pids=()
for s in "${steps[@]}"; do "$s" >"$logs/$s" 2>&1 & pids+=($!); done
rc=0
for i in "${!steps[@]}"; do
    if wait "${pids[$i]}"; then r=ok; else r=FAILED; rc=1; fi
    echo "== ${steps[$i]}: $r"; cat "$logs/${steps[$i]}"
done
if [ $rc = 0 ]; then echo "ALL CHECKS PASSED"; else echo "CHECKS FAILED"; fi
exit $rc
