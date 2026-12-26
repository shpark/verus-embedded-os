/* QEMU riscv32 and riscv64 virt: -bios none enters at the start of RAM in M-mode. */
MEMORY { RAM (rwx) : ORIGIN = 0x80000000, LENGTH = 16M }
REGION_ALIAS(CODE, RAM)
REGION_ALIAS(CONST, RAM)
REGION_ALIAS(LOAD, RAM)
__cores = 4;
INCLUDE sections.ld
