/* QEMU riscv64 virt with OpenSBI, which has the first 2 MiB of RAM and enters the kernel
 * right after it, in S-mode. The last level of the page tables covers the next 2 MiB. */
MEMORY { RAM (rwx) : ORIGIN = 0x80200000, LENGTH = 2M }
REGION_ALIAS(CODE, RAM)
REGION_ALIAS(CONST, RAM)
REGION_ALIAS(LOAD, RAM)
SECTIONS
{
  /* S-mode cannot execute what tasks can, so the code that switches between page tables
   * is apart from the rest. */
  .trap : ALIGN(4K) {
    __image_start = .;
    KEEP(*(.text.init)) *(.text.trap)
    . = ALIGN(4K);
  } > CODE
}
__cores = 1;
INCLUDE sections.ld
/* For the header in arch/riscv_s/boot.rs, which must come first. */
__image_size = __app_end - __image_start;
ASSERT(_start == __image_start && _start == 0x80200000, "the image header is misplaced")
