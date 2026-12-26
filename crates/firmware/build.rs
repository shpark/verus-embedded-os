fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let script = match std::env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "riscv32" | "riscv64" => "qemu_virt_riscv.ld",
        "aarch64" => "qemu_virt_arm64.ld",
        "arm" => "qemu_mps2_an505.ld",
        arch => panic!("no board support for target architecture {arch}"),
    };
    println!("cargo:rustc-link-arg-bins=-T{dir}/link/{script}");
    println!("cargo:rerun-if-changed=link/{script}");
}
