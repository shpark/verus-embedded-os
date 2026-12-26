// Compare the rule in kernel-core/src/protect.rs (`Pmp::allows`) with the RTL, on random
// layouts like those of the kernel: stack, code, constants, variables, deny the rest.
#include "Vtop.h"
#include <cstdio>
#include <cstdlib>
#include <map>
#include <random>
#include <string>
typedef uint32_t u32;
static Vtop *top;
static void step() { top->clk = 0; top->eval(); top->clk = 1; top->eval(); }
static void csr(u32 a, u32 v) { top->cfg_addr = a; top->cfg_wdata = v; top->cfg_wen = 1; step(); top->cfg_wen = 0; }

struct Entry { u32 addr, cfg; };
static Entry entries[5];
static u32 R, W, X;

// protect.rs: the lowest entry that matches decides. NAPOT: the ones at the end of
// `addr`, and the zero before them, do not count.
static bool model(u32 a, u32 bit) {
    for (auto &e : entries) {
        u32 ignored = e.addr ^ (e.addr + 1);
        if ((e.cfg & 0x18) == 0x18 && ((a >> 2 ^ e.addr) & ~ignored) == 0) return e.cfg & bit;
    }
    return false;
}
static bool data(u32 a, bool write) { top->addr = a; top->write = write; top->eval(); return !top->data_denied; }
static bool fetch(u32 a, bool wide) { top->addr = a; top->wide = wide; top->eval(); return !top->fetch_denied; }

static void show(const char *name, u32 a) {
    printf("  %08x %-28s model: %s   RTL, 16-bit: %s   RTL, 32-bit: %s\n", a, name, model(a, X) ? "yes" : "no ",
        fetch(a, false) ? "yes" : "no ", fetch(a, true) ? "yes" : "no ");
}

static void load(bool swapped, const u32 base[4], const u32 size[4]) {
    R = swapped ? 4 : 1, W = 2, X = swapped ? 1 : 4;
    const u32 rights[4] = {R | W, R | X, R, R | W}; // stack, code, constants, variables
    for (int i = 0; i < 4; i++) entries[i] = {base[i] >> 2 | (size[i] / 8 - 1), 0x18 | rights[i]};
    entries[4] = {0x1fffffff, 0x18};
    for (int i = 0; i < 5; i++) csr(0x3b0 + i, entries[i].addr);
    csr(0x3a0, entries[0].cfg | entries[1].cfg << 8 | entries[2].cfg << 16 | entries[3].cfg << 24);
    csr(0x3a1, entries[4].cfg);
}

int main(int argc, char **argv) {
    int layouts = argc > 1 ? atoi(argv[1]) : 20000;
    top = new Vtop;
    top->rst_n = 0; step(); top->rst_n = 1;

    // One layout in which kernel memory lies below the code, and a stack above it.
    const u32 base[4] = {0x20002000, 0x20001000, 0x20004000, 0x20005000}, size[4] = {4096, 4096, 4096, 4096};
    load(true, base, size);
    printf("May a task execute at ...\n");
    show("two bytes before the code", 0x20000ffe);
    show("the start of the code", 0x20001000);
    show("the last two bytes of code", 0x20001ffe);
    show("the stack above the code", 0x20002000);

    std::mt19937 rng(1);
    for (bool swapped : {true, false}) {
        std::map<std::string, long> wrong;
        long checks = 0;
        for (int n = 0; n < layouts; n++) {
            u32 b[4], s[4];
            for (int i = 0; i < 4; i++) {
                bool apart;
                do { // powers of two from 32 bytes to 64 KiB, at multiples of their size, apart
                    s[i] = 32u << rng() % 12;
                    b[i] = 0x20000000 + (rng() % 0x80000 & ~(s[i] - 1));
                    apart = true;
                    for (int j = 0; j < i; j++) apart &= b[i] + s[i] <= b[j] || b[j] + s[j] <= b[i];
                } while (!apart);
            }
            load(swapped, b, s);
            for (int k = 0; k < 100; k++) {
                int i = rng() % 4;
                u32 edge = rng() % 2 ? b[i] : b[i] + s[i], a = edge + rng() % 16 - 8;
                checks++;
                wrong["load"] += data(a, false) != model(a, R);
                wrong["store"] += data(a, true) != model(a, W);
                a &= ~1u;
                bool m = model(a, X), f = fetch(a, false);
                wrong["16-bit fetch, RTL allows more"] += f && !m;
                wrong["16-bit fetch, RTL allows less"] += !f && m;
                // A 32-bit instruction needs both halves.
                m = m && model(a + 2, X), f = fetch(a, true);
                wrong["32-bit fetch, RTL allows more"] += f && !m;
                wrong["32-bit fetch, RTL allows less"] += !f && m;
            }
        }
        printf("\nBit order %s: %d layouts, %ld addresses near edges. Differences:\n",
            swapped ? "R=4 W=2 X=1 (erratum E6)" : "R=1 W=2 X=4 (as the ISA says)", layouts, checks);
        for (auto &w : wrong) printf("  %-32s %ld\n", w.first.c_str(), w.second);
    }
}
