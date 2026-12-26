/* Raspberry Pi Pico 2, all in RAM: `picotool load -x` starts it and leaves flash alone.
 * The boot ROM searches RAM from the first address that was loaded.
 * No kernel memory may come right before .text: a task on Hazard3 can execute the two
 * bytes before its region, see TRUSTED.md. */
MEMORY { RAM (rwx) : ORIGIN = 0x20000000, LENGTH = 520K }
REGION_ALIAS(CODE, RAM)
REGION_ALIAS(CONST, RAM)
REGION_ALIAS(LOAD, RAM)
__cores = 1;
INCLUDE sections.ld
