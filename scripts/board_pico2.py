"""Run images on a Raspberry Pi Pico 2 through its own USB port, for run-board.py.

The board must be in the USB mode of its boot ROM (BOOTSEL): `picotool` then loads the
image into RAM and starts it. The image must be built with the feature `pico2-usb`; it
appears as a serial port, and goes back to BOOTSEL when it ends. Devices are chosen by
their USB IDs, and the port by the socket that the board is plugged into, so no other
device is ever opened.
"""

import fcntl
import glob
import io
import os
import select
import struct
import subprocess
import sys
import termios
import time
import tty

USB = "/sys/bus/usb/devices"
DEV = "/dev"
BOOTSEL = {"idVendor": "2e8a", "idProduct": "000f"}
# As in crates/firmware/src/board/rp2350_usb.rs. The IDs are for tests by anyone, so
# the name counts too.
CONSOLE = {"idVendor": "1209", "idProduct": "0001", "product": "verus-kernel console"}
RAM = range(0x2000_0000, 0x2008_2001)


def attribute(device, name):
    try:
        with open(f"{device}/{name}") as file:
            return file.read().strip()
    except OSError:
        return None  # no such attribute, or the device has just gone


def devices(wanted):
    return [d for d in glob.glob(f"{USB}/*") if all(attribute(d, k) == v for k, v in wanted.items())]


def check_image(elf):
    """Refuse what `picotool` would write to flash, or not start."""
    with open(elf, "rb") as file:
        data = file.read()
    if data[:5] != b"\x7fELF\x01":
        raise RuntimeError(f"{elf} is no 32-bit ELF file")
    (table,), (count,) = struct.unpack_from("<I", data, 28), struct.unpack_from("<H", data, 44)
    for i in range(count):
        kind, _, _, address, size = struct.unpack_from("<5I", data, table + 32 * i)
        if kind == 1 and size and not (address in RAM and address + size in RAM):
            raise RuntimeError(f"{elf} has a part at {address:#x}, outside of RAM")


class Port(io.FileIO):
    """An open serial port, as far as run-board.py uses it."""

    timeout = None

    def read(self, size=-1):
        try:
            data = super().read(size)
        except OSError:
            data = b""
        if data == b"":
            print("\nrun-board: the board has left without a last line", file=sys.stderr)
            sys.exit(3)
        return data or b""

    def write(self, data):
        end = time.monotonic() + 5
        while data and time.monotonic() < end:
            select.select([], [self], [], 0.1)
            try:
                data = data[super().write(data) or 0 :]
            except OSError:
                return  # the board has left: `read` reports that
        if data:
            print("\nrun-board: the board does not take its input", file=sys.stderr)
            sys.exit(124)


def open_port(device, deadline, baud=termios.B115200):
    """Open the serial port of a USB device, once it is there and we may."""
    while True:
        try:
            [name] = os.listdir(f"{device}/{os.path.basename(device)}:1.0/tty")
            port = Port(os.open(f"{DEV}/{name}", os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK), "r+")
            break
        except (OSError, ValueError) as error:
            if time.monotonic() > deadline:
                raise RuntimeError(f"cannot open the serial port of the board: {error}")
            time.sleep(0.02)
    try:
        # At once, since until then Linux sends back what it receives. TCSANOW, because
        # the default throws away what has already come.
        tty.setraw(port, termios.TCSANOW)
        settings = termios.tcgetattr(port)
        settings[2] |= termios.CLOCAL
        settings[4] = settings[5] = baud
        termios.tcsetattr(port, termios.TCSANOW, settings)
        fcntl.ioctl(port, termios.TIOCEXCL)
    except termios.error as error:
        raise RuntimeError(f"cannot set up the serial port of the board: {error}")
    return port


def accessible(device):
    """Whether we may use a USB device. Linux grants that shortly after it appears."""
    bus, number = attribute(device, "busnum"), attribute(device, "devnum")
    return bool(bus and number) and os.access(f"{DEV}/bus/usb/{bus:0>3}/{number:0>3}", os.W_OK)


def find_bootsel():
    """The board in BOOTSEL. One that still runs an image of ours is asked to go there."""
    start = time.monotonic()
    asked = False
    patience = 2  # then `picotool` can say what is wrong
    while (waited := time.monotonic() - start) < 8:
        found = devices(BOOTSEL)
        if len(found) > 1:
            raise RuntimeError("more than one board in BOOTSEL")
        if found:
            if accessible(found[0]) or patience <= 0:
                return found[0]
            patience -= 0.05
            time.sleep(0.05)
            continue
        running = devices(CONSOLE)
        # It may be about to go by itself, after the image before this one.
        if waited > 1 and len(running) == 1 and not asked:
            asked = True
            try:
                # A rate of 1200 baud is a common way to ask for this.
                open_port(running[0], time.monotonic() + 1, termios.B1200).close()
            except (OSError, RuntimeError):
                pass  # it went in between
        time.sleep(0.05)
    raise RuntimeError("no Pico 2 in BOOTSEL: hold its button while you plug it in")


def load(elf, port):
    """Load and start. Returns the open port."""
    if port:
        raise RuntimeError("BOARD_PORT is not for this board: its port is found by USB ID")
    check_image(elf)
    board = find_bootsel()
    select = ["--bus", attribute(board, "busnum"), "--address", attribute(board, "devnum")]
    command = ["picotool", "load", "-x", elf, "-t", "elf", *select]
    try:
        done = subprocess.run(command, capture_output=True, text=True, timeout=30, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        raise RuntimeError("picotool does not come to an end")
    if done.returncode != 0:
        raise RuntimeError(f"picotool: {(done.stderr or done.stdout).strip()}")
    # The same socket, so `board` now names our device, if any.
    start = time.monotonic()
    deadline = start + 30
    while board not in devices(CONSOLE):
        if board in devices(BOOTSEL) and time.monotonic() > start + 3:
            raise RuntimeError("the image has not appeared on USB, and the board is back in BOOTSEL")
        if time.monotonic() > deadline:
            raise RuntimeError("the image has started but does not appear on USB; what does the LED do?")
        time.sleep(0.02)
    return open_port(board, deadline)
