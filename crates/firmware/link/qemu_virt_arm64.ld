/* QEMU arm64 virt: RAM starts at 0x40000000; QEMU puts the device tree there. */
OUTPUT_ARCH(aarch64)
ENTRY(_start)

MEMORY { RAM (rwx) : ORIGIN = 0x40080000, LENGTH = 15M }

SECTIONS
{
  .text : { KEEP(*(.text.init)) *(.text .text.*) } > RAM
  .rodata : ALIGN(16) { *(.rodata .rodata.*) } > RAM
  .data : ALIGN(16) { *(.data .data.*) } > RAM
  .bss (NOLOAD) : ALIGN(16) {
    __bss_start = .;
    *(.bss .bss.*) *(COMMON)
    . = ALIGN(16);
    __bss_end = .;
  } > RAM
  .stack (NOLOAD) : ALIGN(4096) { . += 16K; __stack_top = .; } > RAM
  /DISCARD/ : { *(.eh_frame*) }
}
