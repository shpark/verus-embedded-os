/* QEMU riscv32 and riscv64 virt: RAM starts at 0x80000000; -bios none enters there in M-mode.
 * Tasks may access .text, .rodata, .bss and .data, and their own part of .stacks. */
OUTPUT_ARCH(riscv)
ENTRY(_start)

MEMORY { RAM (rwx) : ORIGIN = 0x80000000, LENGTH = 16M }

SECTIONS
{
  .text : { __text_start = .; KEEP(*(.text.init)) *(.text .text.*) . = ALIGN(4096); __text_end = .; } > RAM
  .rodata : ALIGN(4096) {
    __rodata_start = .;
    *(.rodata .rodata.*) *(.srodata .srodata.*)
    . = ALIGN(4096);
    __rodata_end = .;
  } > RAM
  .stacks (NOLOAD) : ALIGN(4096) { *(.bss.stacks) } > RAM
  .kernel (NOLOAD) : ALIGN(4096) {
    __kernel_start = .;
    __bss_start = .;
    *(.bss.kernel)
    . = ALIGN(16);
    __stack_bottom = .;
    . += 16K;
    __stack_top = .;
    . = ALIGN(4096);
    __kernel_end = .;
  } > RAM
  .bss (NOLOAD) : ALIGN(4096) {
    __app_start = .;
    *(.bss .bss.*) *(COMMON) *(.sbss .sbss.*)
    . = ALIGN(16);
    __bss_end = .;
  } > RAM
  .data : ALIGN(16) {
    PROVIDE(__global_pointer$ = . + 0x800);
    *(.sdata .sdata.*) *(.data .data.*)
    . = ALIGN(4096);
    __app_end = .;
  } > RAM
  /DISCARD/ : { *(.eh_frame*) }
}
