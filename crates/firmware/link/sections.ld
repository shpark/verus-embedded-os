/* Shared by all boards. A board's script defines the regions CODE, CONST, RAM and LOAD
 * (where .data is stored) and __cores, as board::CORES, and includes this file. It may
 * define __code_size. Tasks may access .text, .rodata, .bss with .data, and their own part
 * of .stacks. Each of these is a power of two in size, at a multiple of its size, because
 * some memory protection units need that. */
ENTRY(_start)
PROVIDE(__code_size = 64K);
SECTIONS
{
  .text : ALIGN(__code_size) {
    __text_start = .;
    KEEP(*(.vectors)) KEEP(*(.text.init)) KEEP(*(.image_def))
    *(.text .text.*)
    . = ALIGN(__code_size);
    __text_end = .;
  } > CODE
  .rodata : ALIGN(16K) {
    __rodata_start = .;
    *(.rodata .rodata.*) *(.srodata .srodata.*)
    . = ALIGN(16K);
    __rodata_end = .;
  } > CONST
  .stacks (NOLOAD) : ALIGN(4096) { *(.bss.stacks) } > RAM
  .kernel (NOLOAD) : ALIGN(4096) {
    __kernel_start = .;
    __bss_start = .;
    *(.bss.kernel)
    . = ALIGN(16);
    __stack_bottom = .;
    . += __cores * 16K;         /* that of core n ends at __stack_top - n * 16K */
    __stack_top = .;
    . = ALIGN(4096);
    __kernel_end = .;
  } > RAM
  .bss (NOLOAD) : ALIGN(8K) {
    __app_start = .;
    . += 16;                    /* never empty: the linker would drop it with its alignment */
    *(.bss .bss.*) *(COMMON) *(.sbss .sbss.*)
    . = ALIGN(16);
    __bss_end = .;
  } > RAM
  .data : ALIGN(16) {
    __data_start = .;
    PROVIDE(__global_pointer$ = . + 0x800);
    *(.sdata .sdata.*) *(.data .data.*)
    . = ALIGN(8K);
    __data_end = .;
    __app_end = .;
  } > RAM AT> LOAD
  __data_load = LOADADDR(.data);
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.eh_frame*) }
}
ASSERT(__text_end - __text_start == __code_size, "code does not fit its region")
ASSERT(__rodata_end - __rodata_start == 16K, "constants do not fit their region")
ASSERT(__app_end - __app_start == 8K, "variables do not fit their region")
