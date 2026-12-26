ENTRY(_start)
MEMORY { RAM : ORIGIN = 0x40800000, LENGTH = 256K }
SECTIONS {
  .text : { *(.text.init) *(.text .text.*) *(.rodata .rodata.*) *(.srodata .srodata.*) *(.data .data.* .sdata .sdata.*) } > RAM
  .bss (NOLOAD) : ALIGN(16) { *(.bss .bss.* .sbss .sbss.*) } > RAM
  .stack (NOLOAD) : ALIGN(16) { . += 16K; __stack = .; } > RAM
}
