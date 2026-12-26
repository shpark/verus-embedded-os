#!/usr/bin/env python3
"""Run a firmware ELF on a board: load it into RAM, copy its serial output to
stdout, and exit with the status that its last line reports.

usage: run-board.py [<board>] <elf>     the board may also come from BOARD

QEMU_TIMEOUT (seconds, without loading) and QEMU_STDIN (forward stdin) are as for
run-qemu.sh, so that this can be the runner of qemu-test.py, with --jobs 1.
A task can print that last line too, so this trusts the image. BOARD_PORT overrides
the serial port. Exit status 124 means timeout, 125 that loading failed, and 3 that
the chip has reset. Flash is never written. The ESP32 needs a Python that has
esptool, and the Pico 2 needs picotool: see board_pico2.py.
"""

import contextlib
import os
import re
import select
import struct
import sys
import time

import board_pico2


def load_esp32c6(elf, port):
    """Reset into the download mode of the ROM, load, start. Returns the open port."""
    from esptool import bin_image, targets

    chip = targets.ESP32C6ROM(port)
    chip.connect()  # fails if this is another chip
    console = chip._port.baudrate
    chip.change_baud(921600)
    image = bin_image.ELFFile(elf)
    size = chip.ESP_RAM_BLOCK
    for section in image.sections:
        blocks = [section.data[i : i + size] for i in range(0, len(section.data), size)]
        chip.mem_begin(len(section.data), len(blocks), size, section.addr)
        for number, block in enumerate(blocks):
            chip.mem_block(block, number)
    chip.change_baud(console)
    start = struct.pack("<II", 0, image.entrypoint)
    chip.command(chip.ESP_MEM_END, start, wait_response=False)
    # The answer is one frame between two 0xC0. The kernel's output follows at once.
    chip._port.timeout = 1
    chip._port.read_until(b"\xc0")
    chip._port.read_until(b"\xc0")
    return chip._port


# Each: how to load and start, and the serial port.
BOARDS = {
    "esp32c6": (load_esp32c6, "/dev/ttyUSB0"),
    "pico2": (board_pico2.load, None),  # finds it by its USB IDs
}

LAST_LINE = re.compile(rb"^verus-kernel: exit (\d+)\r?\n", re.MULTILINE)
# The ROM of an ESP32 says this when the chip has reset.
RESET = b"ESP-ROM:"


def run(port, timeout, forward):
    """Copy the output until the last line, and the input if asked to."""
    end = time.monotonic() + timeout
    seen = b""
    inputs = [port.fileno()] + [0] * forward
    port.timeout = 0
    while (left := end - time.monotonic()) > 0:
        ready, _, _ = select.select(inputs, [], [], left)
        if 0 in ready:
            data = os.read(0, 4096)
            if data:
                port.write(data)
            else:
                inputs.remove(0)
        if port.fileno() in ready:
            data = port.read(4096)
            os.write(1, data)
            seen += data
            if last := LAST_LINE.search(seen):
                return min(int(last[1]), 255)  # more would wrap around, perhaps to 0
            if RESET in seen:
                print("\nrun-board: the chip has reset", file=sys.stderr)
                return 3
    return 124


def main():
    args = sys.argv[1:]
    if len(args) == 1 and "BOARD" in os.environ:
        args.insert(0, os.environ["BOARD"])
    if len(args) != 2 or args[0] not in BOARDS or not os.path.isfile(args[1]):
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    load, port = BOARDS[args[0]]
    # Loading tools chat on stdout, which is for the output of the board.
    try:
        with contextlib.redirect_stdout(open(os.devnull, "w")):
            port = load(args[1], os.environ.get("BOARD_PORT", port))
    except (ImportError, OSError, RuntimeError) as error:
        print(f"run-board: cannot load: {error}", file=sys.stderr)
        sys.exit(125)
    sys.exit(run(port, float(os.environ.get("QEMU_TIMEOUT", 10)), "QEMU_STDIN" in os.environ))


if __name__ == "__main__":
    main()
