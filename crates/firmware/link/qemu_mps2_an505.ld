/* QEMU mps2-an505, Secure aliases: the vector table is at 0x10000000 at reset. */
ENTRY(_start)

MEMORY
{
  CODE (rx) : ORIGIN = 0x10000000, LENGTH = 4M
  RAM (rwx) : ORIGIN = 0x38000000, LENGTH = 2M
}

SECTIONS
{
  .text : { KEEP(*(.vectors)) *(.text .text.*) } > CODE
  .rodata : ALIGN(8) { *(.rodata .rodata.*) } > CODE
  .data : ALIGN(8) { __data_start = .; *(.data .data.*) . = ALIGN(8); __data_end = .; } > RAM AT> CODE
  __data_load = LOADADDR(.data);
  .bss (NOLOAD) : ALIGN(8) {
    __bss_start = .;
    *(.bss .bss.*) *(COMMON)
    . = ALIGN(8);
    __bss_end = .;
  } > RAM
  .stack (NOLOAD) : ALIGN(8) { . += 16K; __stack_top = .; } > RAM
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.eh_frame*) }
}
