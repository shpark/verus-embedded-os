/* QEMU arm64 virt: RAM starts at 0x40000000; QEMU puts the device tree there.
 * The page tables cover the first 2 MiB of it. */
MEMORY { RAM (rwx) : ORIGIN = 0x40080000, LENGTH = 1536K }
REGION_ALIAS(CODE, RAM)
REGION_ALIAS(CONST, RAM)
REGION_ALIAS(LOAD, RAM)
INCLUDE sections.ld
