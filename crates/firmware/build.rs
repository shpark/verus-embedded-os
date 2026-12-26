//! Selects the board: the feature of the same name, or else the QEMU machine for the target.

/// Boards other than the default for a target, and the architectures they have.
const BOARDS: &[(&str, &[&str])] =
    &[("esp32c6", &["riscv32"]), ("pico2", &["arm", "riscv32"]), ("qemu_virt_sbi", &["riscv64"])];

fn main() {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let arch = var("CARGO_CFG_TARGET_ARCH");
    let chosen: Vec<_> =
        BOARDS.iter().filter(|(name, _)| !var(&format!("CARGO_FEATURE_{}", name.to_uppercase())).is_empty()).collect();
    let board = match (chosen.as_slice(), arch.as_str()) {
        ([(name, archs)], _) => {
            assert!(archs.contains(&arch.as_str()), "board {name} has no {arch} CPU");
            name
        }
        ([], "riscv32" | "riscv64") => "qemu_virt_riscv",
        ([], "aarch64") => "qemu_virt_arm64",
        ([], "arm") => "qemu_mps2_an505",
        ([], _) => panic!("no board for target architecture {arch}"),
        _ => panic!("more than one board: {chosen:?}"),
    };
    println!("cargo:rustc-check-cfg=cfg(board, values(any()))");
    println!("cargo:rustc-cfg=board=\"{board}\"");
    let dir = var("CARGO_MANIFEST_DIR");
    println!("cargo:rustc-link-arg-bins=-L{dir}/link");
    let script = if var("CARGO_FEATURE_PICO2_FLASH").is_empty() { board } else { "pico2_flash" };
    println!("cargo:rustc-link-arg-bins=-T{dir}/link/{script}.ld");
    println!("cargo:rerun-if-changed=link");
}
