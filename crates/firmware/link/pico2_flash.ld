/* Raspberry Pi Pico 2, code and constants in flash. The boot ROM searches the first
 * 4 KiB for .image_def. */
MEMORY
{
  CODE (rx) : ORIGIN = 0x10000000, LENGTH = 4M
  RAM (rwx) : ORIGIN = 0x20000000, LENGTH = 520K
}
REGION_ALIAS(CONST, CODE)
REGION_ALIAS(LOAD, CODE)
__cores = 1;
INCLUDE sections.ld
