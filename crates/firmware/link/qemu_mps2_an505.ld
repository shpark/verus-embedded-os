/* QEMU mps2-an505, Secure aliases: the vector table is at 0x10000000 at reset.
 * Tasks may access .text, .rodata, .bss and .data, and their own part of .stacks. */
ENTRY(_start)

MEMORY
{
  CODE (rx) : ORIGIN = 0x10000000, LENGTH = 4M
  RAM (rwx) : ORIGIN = 0x38000000, LENGTH = 2M
}

SECTIONS
{
  .text : { __text_start = .; KEEP(*(.vectors)) *(.text .text.*) . = ALIGN(4096); __text_end = .; } > CODE
  .rodata : ALIGN(4096) {
    __rodata_start = .;
    *(.rodata .rodata.*)
    . = ALIGN(4096);
    __rodata_end = .;
  } > CODE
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
    *(.bss .bss.*) *(COMMON)
    . = ALIGN(16);
    __bss_end = .;
  } > RAM
  .data : ALIGN(16) {
    __data_start = .;
    *(.data .data.*)
    . = ALIGN(4096);
    __data_end = .;
    __app_end = .;
  } > RAM AT> CODE
  __data_load = LOADADDR(.data);
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.eh_frame*) }
}
