#!/usr/bin/env python3
"""Test scripts/board_pico2.py with a made-up /sys, a pseudo terminal in place of the
board, and a stand-in for picotool. Touches no device. Run by scripts/usb-test.sh."""

import fcntl
import importlib.util
import os
import pty
import struct
import sys
import tempfile
import termios
import threading
import time
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parents[2] / "scripts"
sys.path.insert(0, str(SCRIPTS))
import board_pico2 as pico2  # noqa: E402

spec = importlib.util.spec_from_file_location("run_board", SCRIPTS / "run-board.py")
run_board = importlib.util.module_from_spec(spec)
spec.loader.exec_module(run_board)

OTHER = {"idVendor": "1209", "idProduct": "0001", "product": "someone else's test"}


class Fake:
    """A PC with one board, which prints `says` once its image runs."""

    def __init__(self, root, says):
        self.root = Path(root)
        self.says = says
        self.heard = b""
        self.master, slave = pty.openpty()
        self.slave = slave  # stays open, so that the terminal lives as long as we do
        (self.root / "bin").mkdir()
        (self.root / "dev").mkdir()
        (self.root / "dev/ttyACM7").symlink_to(os.ttyname(slave))
        pico2.USB, pico2.DEV = str(self.root / "sys"), str(self.root / "dev")
        os.environ["PATH"] = f"{self.root}/bin:{os.environ['PATH']}"
        self.node = self.root / "dev/bus/usb/003/042"
        self.node.parent.mkdir(parents=True)
        tool = self.root / "bin/picotool"
        tool.write_text(f'#!/bin/sh\n[ -w {self.node} ] || exit 9\necho "$@" >{self.root}/called\nexit $(cat {self.root}/status)\n')
        tool.chmod(0o755)
        (self.root / "status").write_text("0")

    def device(self, socket, ids):
        """Something is plugged into a socket, or has turned into something else."""
        # Linux grants access only a little later.
        self.node.touch()
        self.node.chmod(0)
        threading.Timer(0.2, lambda: self.node.exists() and self.node.chmod(0o600)).start()
        path = self.root / "sys" / socket
        path.mkdir(parents=True, exist_ok=True)
        for name in ("product", "idProduct", "idVendor"):
            (path / name).unlink(missing_ok=True)
        for name, value in {**ids, "busnum": "3", "devnum": "42"}.items():
            (path / name).write_text(value + "\n")
        (path / f"{socket}:1.0/tty/ttyACM7").mkdir(parents=True, exist_ok=True)

    def board(self):
        """What the board does: go to BOOTSEL if asked to, then run what picotool loads."""
        if f"{pico2.USB}/1-2.3" in pico2.devices(pico2.CONSOLE):
            while termios.tcgetattr(self.slave)[5] != termios.B1200:
                time.sleep(0.01)
            time.sleep(0.1)
            fcntl.ioctl(self.slave, termios.TIOCNXCL)  # a real port would be a new one
            self.device("1-2.3", pico2.BOOTSEL)
        while not (self.root / "called").exists():
            time.sleep(0.01)
        time.sleep(0.1)
        self.device("1-2.3", pico2.CONSOLE)
        time.sleep(0.2)
        os.write(self.master, self.says)
        if b"?" in self.says:
            self.heard = os.read(self.master, 100)
            os.write(self.master, b"verus-kernel: exit 7\n")


def elf(root, address):
    """Just as much of an image as the loader looks at."""
    path = Path(root) / "image"
    header = b"\x7fELF\x01" + bytes(23) + struct.pack("<I", 52) + bytes(12) + struct.pack("<H", 1)
    path.write_bytes(header.ljust(52, b"\0") + struct.pack("<8I", 1, 0, address, address, 16, 16, 5, 4))
    return str(path)


def run(fake, image, timeout=2.0, typed=None):
    """What run-board.py would exit with and print, or the error of the loader."""
    saved = os.dup(1), os.dup(0)
    out = tempfile.TemporaryFile()
    os.dup2(out.fileno(), 1)
    if typed:
        reader, writer = os.pipe()
        os.write(writer, typed)
        os.dup2(reader, 0)
    try:
        status = run_board.run(pico2.load(image, None), timeout, typed is not None)
    except RuntimeError as error:
        status = str(error)
    except SystemExit as leaving:
        status = leaving.code
    finally:
        os.dup2(saved[0], 1)
        os.dup2(saved[1], 0)
    out.seek(0)
    return status, out.read()


def scenario(says=b"", ids=pico2.BOOTSEL, address=0x2000_0000, status="0", typed=None, others=()):
    with tempfile.TemporaryDirectory() as root:
        fake = Fake(root, says)
        fake.device("1-2.3", ids)
        for socket, other in others:
            fake.device(socket, other)
        (fake.root / "status").write_text(status)
        threading.Thread(target=fake.board, daemon=True).start()
        result = run(fake, elf(root, address), typed=typed)
        called = fake.root / "called"
        time.sleep(0.05)
        return *result, called.read_text() if called.exists() else None, fake.heard


def main():
    ok = b"\x00hello\nverus-kernel: exit 0\n"
    status, output, called, _ = scenario(ok, others=[("1-9", OTHER), ("1-10", pico2.CONSOLE)])
    assert (status, output) == (0, ok), (status, output)
    assert called.split()[:2] == ["load", "-x"] and "--bus 3 --address 42" in called, called
    assert "-f" not in called.split(), "must not reset other devices"

    status, output, _, heard = scenario(b"ready?\n", typed=b"quit\n")
    assert (status, heard) == (7, b"quit\n"), (status, output, heard)

    assert scenario(b"and then nothing\n")[:2] == (124, b"and then nothing\n")

    # The image before this one hangs, but its kernel is still alive.
    result = scenario(ok, ids=pico2.CONSOLE)
    assert result[:2] == (0, ok), result

    status, _, called, _ = scenario(address=0x1000_0000)
    assert "outside of RAM" in status and called is None

    status, _, called, _ = scenario(others=[("1-4", pico2.BOOTSEL)])
    assert "more than one" in status and called is None

    assert "picotool" in scenario(status="1")[0]
    print("loader: ok")


if __name__ == "__main__":
    main()
