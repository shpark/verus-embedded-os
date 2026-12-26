/* QEMU arm64 virt: RAM starts at 0x40000000; QEMU puts the device tree there.
 * The page tables cover the first 2 MiB of it. */
MEMORY { RAM (rwx) : ORIGIN = 0x40080000, LENGTH = 1536K }
REGION_ALIAS(CODE, RAM)
REGION_ALIAS(CONST, RAM)
REGION_ALIAS(LOAD, RAM)
__cores = 4;
__code_size = 128K;             /* the code for several cores needs more in debug builds */
INCLUDE sections.ld
/* For the header in arch/arm64/boot.rs, which must come first and asks for this address. */
__image_size = __app_end - __text_start;
ASSERT(_start == __text_start && _start == 0x40080000, "the image header is misplaced")
