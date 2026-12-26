// Does the UART of the RP2350 (a PL011) behave as the model in ../uart_rx.rs says?
// Runs from RAM, reports over USB. UART1 is looped back inside the chip: no pin is used.
#include <stdio.h>
#include "hardware/clocks.h"
#include "hardware/resets.h"
#include "hardware/structs/uart.h"
#include "pico/bootrom.h"
#include "pico/stdlib.h"

#define RX UART_UARTRIS_RXRIS_BITS
#define TIMEOUT UART_UARTRIS_RTRIS_BITS
#define OVERRUN UART_UARTRIS_OERIS_BITS
static uart_hw_t *const u = uart1_hw;

static int raw(uint32_t bit) { return (u->ris & bit) != 0; }
static int waiting(void) { return !(u->fr & UART_UARTFR_RXFE_BITS); }
static uint8_t take(void) { return (uint8_t)u->dr; }
static void clear(void) { u->icr = 0x7ff; __dsb(); }
static void send(uint8_t b) { u->dr = b; busy_wait_us(30); } // a byte takes 10 us

static void setup(bool fifo) {
    reset_block_num(RESET_UART1);
    unreset_block_num_wait_blocking(RESET_UART1);
    uint32_t div = clock_get_hz(clk_peri) * 4 / 1000000; // 1 Mbaud
    u->ibrd = div >> 6;
    u->fbrd = div & 63;
    u->lcr_h = 3u << UART_UARTLCR_H_WLEN_LSB | (fifo ? UART_UARTLCR_H_FEN_BITS : 0);
    u->ifls = 0; // the lowest trigger level, 1/8 of 32 bytes
    u->cr = UART_UARTCR_LBE_BITS | UART_UARTCR_TXE_BITS | UART_UARTCR_RXE_BITS | UART_UARTCR_UARTEN_BITS;
    clear();
}

static void questions(void) {
    setup(false);
    printf("no FIFO, idle: raw=%d waiting=%d\n", raw(RX), waiting());
    send('a');
    printf("one byte: raw=%d waiting=%d\n", raw(RX), waiting());
    clear();
    int at_once = raw(RX);
    busy_wait_ms(1);
    printf("cleared while it waits: raw=%d, 1 ms later raw=%d waiting=%d\n", at_once, raw(RX), waiting());
    take();
    send('b');
    take();
    printf("taken, not cleared: raw=%d waiting=%d\n", raw(RX), waiting());
    clear();
    int look = waiting();
    send('c');
    clear();
    busy_wait_ms(1);
    printf("empty, then clear: saw %d, left with raw=%d waiting=%d\n", look, raw(RX), waiting());
    setup(false);
    send(1);
    send(2);
    int over = raw(OVERRUN);
    printf("no FIFO, 2 sent, none taken: overrun=%d, got %d\n", over, take());

    setup(true);
    for (int n = 1; n <= 5; n++) {
        u->dr = n;
        busy_wait_us(11);
        printf("FIFO, %d sent: raw=%d\n", n, raw(RX));
    }
    clear();
    busy_wait_ms(1);
    printf("FIFO, cleared with 5 waiting: raw=%d timeout=%d\n", raw(RX), raw(TIMEOUT));
    send(6);
    printf("FIFO, one more: raw=%d\n", raw(RX));
    setup(true);
    send(1);
    busy_wait_us(100);
    int t = raw(TIMEOUT);
    clear();
    busy_wait_ms(1);
    printf("FIFO, timeout not enabled, one byte, then silence: timeout=%d, cleared, 1 ms later timeout=%d waiting=%d\n", t, raw(TIMEOUT), waiting());
}

// Send more than the FIFO holds. Which bytes come out, and is the next one right?
static void overflow(void) {
    static const uint32_t totals[] = {31, 32, 33, 40, 100};
    for (int i = 0; i < 5; i++) {
        setup(true);
        for (uint32_t n = 0; n < totals[i]; n++) send(n);
        int over = raw(OVERRUN);
        uint32_t count = 0, wrong = 0, last = 0;
        while (waiting() && count < 200) {
            last = take();
            wrong += last != count++;
        }
        send(0xEE);
        uint32_t next = waiting() ? take() : 0;
        printf("FIFO, %lu sent, none taken: overrun=%d; got %lu, wrong %lu, last %lu; then sent 238, got %lu\n",
            totals[i], over, count, wrong, last, next);
    }
}

// As board/pl011.rs of the kernel uses it: FIFO on, both interrupts enabled, never cleared
// by hand, and read until empty. No handler runs here, so only the raw bits are looked at.
static void driver(uint32_t rounds) {
    setup(true);
    u->imsc = UART_UARTIMSC_RXIM_BITS | UART_UARTIMSC_RTIM_BITS;
    send(1);
    busy_wait_us(100);
    int first = raw(TIMEOUT);
    clear();
    busy_wait_ms(1);
    printf("FIFO, timeout enabled, one byte: timeout=%d, cleared, 1 ms later timeout=%d waiting=%d\n", first, raw(TIMEOUT), waiting());
    setup(true);
    u->imsc = UART_UARTIMSC_RXIM_BITS | UART_UARTIMSC_RTIM_BITS;
    uint32_t seed = 0x2545F491, silent = 0, order = 0, stuck = 0, bytes = 0;
    for (uint32_t i = 0; i < rounds; i++) {
        seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5;
        uint32_t n = 1 + (seed >> 8) % 12, sent = 0;
        for (; sent < n; sent++) u->dr = (uint8_t)(bytes + sent);
        busy_wait_us(10 * n + 60); // the bytes, then more than 32 bit times of silence
        silent += !raw(RX) && !raw(TIMEOUT);
        while (waiting()) order += take() != (uint8_t)bytes++;
        busy_wait_us(1);
        stuck += raw(RX) || raw(TIMEOUT);
    }
    printf("driver: %lu bursts, %lu bytes. Bytes wait but no interrupt %lu, order %lu, interrupt when empty %lu\n", rounds, bytes, silent, order, stuck);
}

static void conformance(uint32_t rounds) {
    setup(false);
    uint32_t seed = 0x2545F491, sent = 0, held = 0, value = 0;
    uint32_t arrive = 0, alarm = 0, order = 0, count = 0, back = 0, back_not = 0, stays = 0, falls = 0;
    for (uint32_t i = 0; i < rounds; i++) {
        seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5;
        int before = raw(RX);
        switch (seed >> 8 & 3) {
        case 0: case 1:
            if (held) break;
            value = sent++ & 0xff;
            send(value);
            held = 1;
            arrive += !raw(RX);
            break;
        case 2:
            if (!held) break;
            order += take() != value;
            held = 0;
            busy_wait_us(1);
            if (before) { if (raw(RX)) stays++; else falls++; }
            break;
        case 3:
            clear();
            busy_wait_us(1);
            if (held) { if (raw(RX)) back++; else back_not++; }
        }
        alarm += !before && raw(RX) && !waiting();
        count += (uint32_t)waiting() != held;
    }
    printf("random: %lu rounds, %lu bytes. Violations: arrival without interrupt %lu, from nothing %lu, order %lu, count %lu\n",
        rounds, sent, arrive, alarm, order, count);
    printf("random: left open by the model: after a clear with a byte waiting, back %lu, not back %lu; after the last byte is taken, stays %lu, falls %lu\n",
        back, back_not, stays, falls);
}

// The datasheet allows only whole words here. The QEMU port writes one byte.
static void priorities(void) {
    volatile uint32_t *word = (volatile uint32_t *)0xE000E430; // interrupts 48 to 51, all spare
    uint32_t saved = *word;
    *word = 0;
    *(volatile uint8_t *)word = 0xff;
    __dsb();
    uint32_t byte = *word;
    *word = 0xff;
    __dsb();
    printf("NVIC priority 0xff: written as a byte reads %#lx, as a word reads %#lx\n", byte, *word);
    *word = saved;
}

int main(void) {
    stdio_init_all();
    while (!stdio_usb_connected()) tight_loop_contents();
    sleep_ms(200);
    printf("probe rp2350, version %u\n", rp2350_chip_version());
    questions();
    overflow();
    driver(5000);
    conformance(100000);
    priorities();
    printf("done\n");
    sleep_ms(500);
    reset_usb_boot(0, 0); // back to BOOTSEL. Flash was not written.
}
