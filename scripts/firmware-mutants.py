#!/usr/bin/env python3
"""Check that the QEMU tests have teeth: plant one bug at a time in a copy of the
firmware, which is not verified, and require that a test fails.

Usage: scripts/firmware-mutants.py [NAME...]     (default: all; needs `. scripts/env.sh`)
"""
import os, shutil, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
JOBS = int(os.environ.get("MUTANT_JOBS", min(6, (os.cpu_count() or 4) // 4 or 1)))
RV32, RV64 = "riscv32imac-unknown-none-elf", "riscv64imac-unknown-none-elf"
SMALL = "small " + RV32 # run with QEMU_CPU=small
SMP = "smp " # run tests/qemu/smp.json instead
ARM64, V8M = "aarch64-unknown-none-softfloat", "thumbv8m.main-none-eabi"
SBI = "sbi " + RV64 # built for S-mode, with the feature qemu_virt_sbi
IMAGE = "image " + ARM64 # run with QEMU_BOOT=image

GRANT = "    if next.index != current {\n        arch::grant_stack(system.layout.stack(next.index));\n    }\n"

# name: (target, file, original text, planted bug). The text must occur exactly once.
MUTANTS = {
    "riscv-stack-not-granted": (RV32, "tasks.rs", GRANT, ""),
    "arm64-stack-not-granted": (ARM64, "tasks.rs", GRANT, ""),
    "v8m-stack-not-granted": (V8M, "tasks.rs", GRANT, ""),
    "result-to-caller": (RV64, "tasks.rs", "arch::set_result(context(next.index), [code", "arch::set_result(context(current), [code"),
    "fault-not-stopped": (RV64, "tasks.rs", "            dispatcher.call(Event::Stop);", "            dispatcher.call(Event::Yield);"),
    "bad-layout": (RV32, "tasks.rs", "stacks: Range { start: stacks, end: stacks +", "stacks: Range { start: stacks, end: stacks + 4096 +"),
    "riscv-privileged-tasks": (RV32, "arch/riscv/mod.rs", "if privileged { MSTATUS_MPP_M } else { 0 }", "MSTATUS_MPP_M"),
    "riscv-swapped-bits": (RV32, "board/qemu_virt_riscv.rs", "[1, 2, 4]", "[4, 2, 1]"),
    "riscv-wait-allowed": (SMALL, "arch/riscv/mod.rs", "MSTATUS_MPIE | MSTATUS_TW |", "MSTATUS_MPIE |"),
    "riscv-wrong-entry": (RV64, "arch/riscv/mod.rs", "csrw pmpaddr0, {}\", in(reg) napot(stack)", "csrw pmpaddr1, {}\", in(reg) napot(stack)"),
    "riscv-ecall-again": (RV64, "arch/riscv/mod.rs", "            words[PC] += 4; // resume after the ecall\n", ""),
    "riscv-encode-load": (RV64, "arch/riscv/encode.rs", "((slot * XB) as u32) << 20", "((slot * 4) as u32) << 20"),
    "riscv-mscratch-kept": (RV32, "arch/riscv/mod.rs", "    csrrw t6, mscratch, t6\n", "    csrr t6, mscratch\n"),
    "arm64-privileged-tasks": (ARM64, "arch/arm64/mod.rs", "if privileged { SPSR_EL1T } else { SPSR_EL0T }", "SPSR_EL1T"),
    "arm64-open-kernel": (ARM64, "arch/arm64/mmu.rs", "level3(index, image, regions));", "level3(index, image, regions) | 1 << 6);"),
    "arm64-stale-tlb": (ARM64, "arch/arm64/mmu.rs", '        asm!("tlbi vaae1, {}", in(reg) (RAM + PAGE * index) >> 12);\n', "        let _ = index;\n"),
    "arm64-old-stack-kept": (ARM64, "arch/arm64/mmu.rs", "    remap(old, None);\n", "    let _ = old;\n"),
    "arm64-encode-sysreg": (ARM64, "arch/arm64/encode.rs", "Sys::Status => 4 << 12,  ", "Sys::Status => 4 << 12 | 1 << 5,  "),
    "v8m-privileged-tasks": (V8M, "arch/armv8m/mod.rs", "if privileged { 0 } else { CONTROL_UNPRIVILEGED }", "0"),
    "v8m-call-left-pending": (V8M, "arch/armv8m/mod.rs", "0b1111 << 12", "0b0111 << 12"),
    "v8m-fault-left-pending": (V8M, "arch/armv8m/mod.rs", "0b1111 << 12", "0b1000 << 12"),
    "v8m-foreign-frame": (V8M, "arch/armv8m/mod.rs", "\n        && stack.start <= sp\n        && sp <= stack.end - size_of::<Frame>()", " || stack.start == sp"),
    "arm64-thread-not-saved": (ARM64, "arch/arm64/encode.rs", "Sys::Thread => 3 << 16 | 13 << 12 | 2 << 5,", "Sys::Thread => 3 << 16 | 13 << 12 | 3 << 5,"),
    "v8m-no-mpu": (V8M, "arch/armv8m/mod.rs", "    MPU_CTRL.write_volatile(MPU_CTRL_ENABLE_PRIVDEFENA);\n", ""),
    "arm64-executable-data": (ARM64, "arch/arm64/mmu.rs", "level3(index, image, regions));", "level3(index, image, regions) & !(1 << 54));"),
    "v8m-non-secure-free": (V8M, "arch/armv8m/mod.rs", """    MPU_CTRL_NS.write_volatile(1);\n    asm!("msr control_ns, {}", in(reg) CONTROL_UNPRIVILEGED);\n""", ""),
    "v8m-current-not-updated": (V8M, "arch/armv8m/mod.rs", "    CURRENT = kernel_entry(why);\n    CURRENT\n", "    kernel_entry(why)\n"),
    "v8m-kernel-stack-unlimited": (V8M, "arch/armv8m/boot.rs", "    msr msplim, r0\n", ""),
    "v8m-report-on-full-stack": (V8M, "arch/armv8m/boot.rs", "    ldr r0, =__stack_top\n    msr msp, r0\n", ""),
    "smp-riscv-one-instance": (SMP + RV64, "tasks.rs", "cast::<T>().wrapping_add(arch::core())", "cast::<T>()"),
    "smp-arm64-one-instance": (SMP + ARM64, "tasks.rs", "cast::<T>().wrapping_add(arch::core())", "cast::<T>()"),
    "smp-riscv-one-stack": (SMP + RV64, "arch/riscv/mod.rs", "    sub sp, sp, t0\n", ""),
    "smp-arm64-one-stack": (SMP + ARM64, "arch/arm64/boot.rs", "sub x0, x0, x1, lsl", "sub x0, x0, xzr, lsl"),
    "smp-riscv-one-timer": (SMP + RV32, "board/mtimer.rs", "wrapping_add(2 * crate::arch::core())", "wrapping_add(0)"),
    "smp-arm64-one-table": (SMP + ARM64, "arch/arm64/mmu.rs", ".wrapping_add(super::core())", ""),
    "smp-arm64-one-grant": (SMP + ARM64, "arch/arm64/mod.rs", "cast::<Range>().wrapping_add(core())", "cast::<Range>()"),
    "smp-riscv-no-lock": (SMP + RV64, "console.rs", "if CORES == 1 {\n        return board::putc(byte);", "if true {\n        return board::putc(byte);"),
    "smp-arm64-no-lock": (SMP + ARM64, "console.rs", "if CORES == 1 {\n        return board::putc(byte);", "if true {\n        return board::putc(byte);"),
    "smp-riscv-no-seize": (SMP + RV64, "console.rs", "if CORES == 1 {\n        return;", "if true {\n        return;"),
    "smp-arm64-no-seize": (SMP + ARM64, "console.rs", "if CORES == 1 {\n        return;", "if true {\n        return;"),
    "v8m-breakpoint-fatal": (V8M, "arch/armv8m/boot.rs", "    .word fault_entry           @ NMI\n    .rept 5 ", "    .word fault_entry           @ NMI\n    .word fault_entry\n    .rept 4 "),
    "smp-arm64-stays-at-el2": (SMP + ARM64, "arch/arm64/boot.rs", "start_secondary:\n    msr daifset, #0xf\n    LEAVE_EL2\n", "start_secondary:\n    msr daifset, #0xf\n"),
    "arm64-stays-at-el2": (IMAGE, "arch/arm64/boot.rs", "    mov x0, #0x3c5 ", "    mov x0, #0x3c9 "),
    "arm64-el1-is-aarch32": (IMAGE, "arch/arm64/boot.rs", "    mov x0, #(1 << 31) ", "    mov x0, #0 "),
    "arm64-stage-2-on": (IMAGE, "arch/arm64/boot.rs", "    msr hcr_el2, x0\n", "    orr x0, x0, #1\n    msr hcr_el2, x0\n"),
    "arm64-wrong-offset": (IMAGE, "arch/arm64/boot.rs", ".quad 0x80000 ", ".quad 0x90000 "),
    "sbi-stack-not-granted": (SBI, "tasks.rs", GRANT, ""),
    "sbi-old-stack-kept": (SBI, "arch/riscv_s/mmu.rs", "    map(old, KERNEL_ONLY);\n", "    let _ = old;\n"),
    "sbi-privileged-tasks": (SBI, "arch/riscv_s/mod.rs", "if privileged { SSTATUS_SPP } else { 0 }", "SSTATUS_SPP"),
    "sbi-writable-code": (SBI, "arch/riscv_s/mmu.rs", "Access::Code => USER | READ | EXECUTE", "Access::Code => USER | READ | WRITE | EXECUTE"),
    "sbi-executable-data": (SBI, "arch/riscv_s/mmu.rs", "Access::ReadWrite => USER | READ | WRITE", "Access::ReadWrite => USER | READ | WRITE | EXECUTE"),
    "sbi-executable-constants": (SBI, "arch/riscv_s/mmu.rs", "Access::Read => USER | READ", "Access::Read => USER | READ | EXECUTE"),
    "sbi-tables-not-switched": (SBI, "arch/riscv_s/mod.rs", "    csrw sscratch, zero\n    SWITCH_TO KERNEL_SPACE\n", "    csrw sscratch, zero\n"),
    "sbi-machine-interrupts": (SBI, "board/qemu_virt_sbi.rs", "2 * BOOT_HART + 1", "2 * BOOT_HART"),
}


def run(name, base):
    target, file, old, new = MUTANTS[name]
    if target == SBI and not (Path(os.environ.get("BOOT_FIRMWARE", "")) / "opensbi-rv64.bin").is_file():
        return False, "NOT RUN: needs scripts/install-boot-firmware.sh and scripts/env.sh"
    tree = base / name
    shutil.copytree(ROOT, tree, ignore=lambda d, names: {".git", ".worktrees", "target"} & set(names) if Path(d) == ROOT else set())
    path = tree / "crates/firmware/src" / file
    mode, target = target.split() if " " in target else ("", target)
    text = path.read_text()
    if text.count(old) != 1:
        return False, f"BROKEN MUTANT: text occurs {text.count(old)} times in {file}"
    path.write_text(text.replace(old, new))
    env = dict(os.environ, CARGO_BUILD_JOBS="4", CARGO_TARGET_DIR=str(tree / "target"), QEMU_CPU="small" if mode == "small" else "",
               QEMU_BOOT="image" if mode == "image" else "")
    suite = ["--suite", "tests/qemu/smp.json"] if mode == "smp" else []
    features = ["--features", "qemu_virt_sbi"] if mode == "sbi" else []
    build = subprocess.run(["cargo", "build", "-q", "-p", "firmware", "--locked", "--target", target, *features],
                           cwd=tree, env=env, capture_output=True, text=True)
    if build.returncode:
        return False, "BROKEN MUTANT: does not build: " + build.stderr[:300]
    test = subprocess.run(["scripts/qemu-test.py", *suite, "--timeout", "4", "--elf-dir", str(tree / "target" / target / "debug")],
                          cwd=tree, env=env, capture_output=True, text=True)
    failed = [l.split()[1] for l in test.stdout.splitlines() if l.startswith("[FAIL")]
    shutil.rmtree(tree)
    if test.returncode == 0:
        return False, "SURVIVED: no test notices this bug"
    if not failed:
        return False, "BROKEN MUTANT: the tests did not run: " + (test.stdout + test.stderr)[-300:]
    return True, "caught by " + ", ".join(failed)


def main():
    names = sys.argv[1:] or list(MUTANTS)
    bad = 0
    with tempfile.TemporaryDirectory(prefix="mutants-") as tmp, ThreadPoolExecutor(JOBS) as pool:
        for name, (ok, message) in zip(names, pool.map(lambda n: run(n, Path(tmp)), names)):
            print(f"[{'ok' if ok else 'FAIL'}] {name}: {message}", flush=True)
            bad += not ok
    print(f"firmware mutants: {len(names) - bad}/{len(names)} caught")
    sys.exit(bad != 0)


main()
