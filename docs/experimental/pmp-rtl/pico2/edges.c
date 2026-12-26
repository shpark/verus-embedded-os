// Instruction fetches at the edges of a PMP region, on the Hazard3 cores of the RP2350.
// Runs from RAM, reports over USB. The simulation in the parent directory predicts the answers.
#include <stdio.h>
#include "hardware/sync.h"
#include "pico/bootrom.h"
#include "pico/stdlib.h"

// Run one instruction in U-mode, and return the cause of the trap.
uint32_t user_fetch(uint32_t address);
__asm__(".pushsection .text.user_fetch, \"ax\"\n.globl user_fetch\n.option push\n.option norvc\n.balign 64\n"
        "user_fetch: csrr t1, mtvec\n la t0, 1f\n csrw mtvec, t0\n csrw mepc, a0\n"
        "li t0, 0x1880\n csrc mstatus, t0\n mret\n"
        ".balign 64\n1: csrr a0, mcause\n csrw mtvec, t1\n li t0, 0x1800\n csrs mstatus, t0\n ret\n.option pop\n.popsection");

static uint16_t pages[3 * 2048] __attribute__((aligned(4096)));

static uint32_t try_at(uint32_t offset, bool wide) {
    volatile uint16_t *code = &pages[offset / 2];
    code[0] = wide ? 0x0073 : 0x9002; // ebreak
    if (wide) code[1] = 0x0010;
    __asm__ volatile("fence\n fence.i");
    uint32_t saved = save_and_disable_interrupts();
    // In U-mode, interrupts would come even so.
    uint32_t enabled;
    __asm__ volatile("csrrw %0, mie, zero" : "=r"(enabled));
    uint32_t cause = user_fetch((uint32_t)pages + offset);
    __asm__ volatile("csrw mie, %0" ::"r"(enabled));
    restore_interrupts(saved);
    return cause;
}

int main(void) {
    stdio_init_all();
    while (!stdio_usb_connected()) tight_loop_contents();
    sleep_ms(200);
    printf("probe rp2350 hazard3, version %u\n", rp2350_chip_version());
    uint32_t start = (uint32_t)pages;
    // Permission bits as erratum E6 has them: R=4, W=2, X=1.
    __asm__ volatile("csrw pmpcfg0, zero\n csrw pmpcfg1, zero");
    __asm__ volatile("csrw pmpaddr0, %0" ::"r"((start + 8192) >> 2 | 511));
    __asm__ volatile("csrw pmpaddr1, %0" ::"r"((start + 4096) >> 2 | 511));
    __asm__ volatile("csrw pmpaddr2, %0" ::"r"(0x1fffffff));
    __asm__ volatile("csrw pmpcfg0, %0" ::"r"(0x181d1e)); // stack RW, code RX, deny the rest
    static const struct { const char *name; uint32_t offset; } at[] = {
        {"2 before code", 4094}, {"start of code", 4096}, {"last 2 of code", 8190}, {"stack", 8192}};
    for (int i = 0; i < 4; i++)
        printf("fetch, %s: 16-bit cause %lu, 32-bit cause %lu\n", at[i].name, try_at(at[i].offset, false), try_at(at[i].offset, true));
    printf("done\n");
    sleep_ms(500);
    reset_usb_boot(0, 0); // back to BOOTSEL. Flash was not written.
}
