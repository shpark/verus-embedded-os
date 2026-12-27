# Source this file from fish: `source scripts/env.fish`. The fish version of env.sh.
# The Verus version stays pinned in env.sh only; this file reads it from there.
set -l env_sh (path dirname (status filename))/env.sh
set -g VERUS_VERSION (string replace -rf '^VERUS_VERSION=' '' <$env_sh)
set -g VERUS_SHA256 (string replace -rf '^VERUS_SHA256=' '' <$env_sh)
set -g VERUS_ROOT "$HOME/.local/opt/verus/$VERUS_VERSION"
set -gx PATH "$VERUS_ROOT/verus-x86-linux" $PATH
# Where scripts/install-boot-firmware.sh puts OpenSBI, U-Boot and TF-A.
# `if`, not `test ...; or set`: `set` would keep the failed status, and `source` return it.
if test -z "$BOOT_FIRMWARE"
    set -g BOOT_FIRMWARE "$HOME/.local/opt/verus-kernel-boot"
end
set -gx BOOT_FIRMWARE $BOOT_FIRMWARE
