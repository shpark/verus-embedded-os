/* QEMU mps2-an505, Secure aliases: the vector table is at 0x10000000 at reset. */
MEMORY
{
  CODE (rx) : ORIGIN = 0x10000000, LENGTH = 4M
  RAM (rwx) : ORIGIN = 0x38000000, LENGTH = 2M
}
REGION_ALIAS(CONST, CODE)
REGION_ALIAS(LOAD, CODE)
__cores = 1;
INCLUDE sections.ld
