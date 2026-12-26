#!/bin/sh
# Compare our PMP rule with the RTL of the RP2350. Needs git and verilator.
# usage: run.sh [<existing clone of Hazard3>]
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
rtl=86fc4e3 # the version in the RP2350, by Hazard3's own documentation
repo=${1:-$work/Hazard3}
[ -d "$repo" ] || git clone -q https://github.com/Wren6991/Hazard3 "$repo"
for f in hazard3_pmp.v hazard3_config.vh hazard3_csr_addr.vh; do
    git -C "$repo" show "$rtl:hdl/$f" > "$work/$f"
done
cp "$here/top.v" "$here/compare.cpp" "$work"
cd "$work"
verilator --cc --exe --build -Wno-fatal -Wno-lint -O3 --top-module top -I. top.v hazard3_pmp.v compare.cpp >build.log 2>&1 || { cat build.log; exit 1; }
obj_dir/Vtop
