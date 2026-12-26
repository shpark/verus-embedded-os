/* ESP32-C6: all in internal RAM, which has one address for code and data. The ROM
 * uses the RAM from 0x4086ad08 on while it loads. */
MEMORY { RAM (rwx) : ORIGIN = 0x40800000, LENGTH = 416K }
REGION_ALIAS(CODE, RAM)
REGION_ALIAS(CONST, RAM)
REGION_ALIAS(LOAD, RAM)
__cores = 1;
INCLUDE sections.ld
