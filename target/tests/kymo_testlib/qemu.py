"""An image run under QEMU to its own verdict, or recorded there by the host."""

import argparse
import re
import socket
import subprocess
import sys
import threading
import time

from . import TIMEOUT_SECONDS, elf

RUN_SECONDS = 300  # at most, for an image run to its verdict
SETTLE_SECONDS = 0.1  # the host makes a few passes over a stopped target
# Where a test image ends the emulation: qemu::exit(, Kymo's or OpSy's,
# whatever its parameter's type, out of line at every optimisation level.
EXIT = "_ZN4qemu4exitE"


def parser() -> argparse.ArgumentParser:
    """The options of a script that takes an image under QEMU to the host."""
    options = argparse.ArgumentParser()
    for name in ("--qemu", "--machine", "--image", "--host"):
        options.add_argument(name, required=True)
    return options


def command(qemu: str, machine: str, image: str, *options: str) -> list[str]:
    """QEMU on an image, which talks through semihosting alone."""
    return [qemu, "-machine", machine, "-kernel", image, "-nographic",
            "-semihosting-config", "enable=on,target=native", "-monitor", "none", "-serial", "none", *options]


def monitor(port: int) -> list[str]:
    """QEMU's options for a monitor on a TCP port, `kymo record --probe qemu`'s."""
    return ["-qmp", f"tcp:127.0.0.1:{port},server=on,wait=off"]


def passed_output(qemu: str, machine: str, image: str, *options: str) -> str:
    """Runs the image, with QEMU's further options, and gives what it printed;
    if it did not pass, prints that and ends the script with status 1.

    It passes when QEMU exits with status 0 and the output holds one RESULT
    line, "RESULT: PASS"."""
    try:
        run = subprocess.run(command(qemu, machine, image, *options), stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                             text=True, timeout=RUN_SECONDS)
    except subprocess.TimeoutExpired as expired:
        print(expired.output or "")
        sys.exit(f"{image} timed out after {RUN_SECONDS} s")
    verdicts = [line for line in run.stdout.splitlines() if "RESULT:" in line]
    if run.returncode != 0 or verdicts != ["RESULT: PASS"]:
        print(run.stdout)
        sys.exit(f"{image} did not pass under QEMU: exit status {run.returncode}, verdicts {verdicts}")
    return run.stdout


def free_port() -> int:
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def wait_for(port: int) -> None:
    deadline = time.monotonic() + TIMEOUT_SECONDS
    while True:
        try:
            socket.create_connection(("127.0.0.1", port), timeout=1).close()
            return
        except OSError:
            if time.monotonic() > deadline:
                raise
            time.sleep(0.05)


def function_address(image: str, name: str) -> int:
    """The address of a function, by its mangled name.

    A nested name with no parameters, ending in E (_ZN4qemu4exitE,
    qemu::exit's), stands for the function whatever its parameters' types:
    one function of that name, else a LookupError.
    """
    any_parameters = name.startswith("_ZN") and name.endswith("E")
    found = {value & ~1 for candidate, value, _, _ in elf.symbols(elf.read(image))
             if candidate == name or (any_parameters and candidate.startswith(name))}
    if len(found) != 1:
        raise LookupError(f"{image} has {len(found)} functions {name}, not one")
    return found.pop()


class Gdb:
    """Just enough of GDB's remote protocol to break on an address, run to it
    and read a register."""

    def __init__(self, port: int):
        self.stream = socket.create_connection(("127.0.0.1", port), timeout=TIMEOUT_SECONDS)

    def send(self, packet: str) -> str:
        self.stream.sendall(f"${packet}#{sum(packet.encode()) % 256:02x}".encode())
        reply = b""
        while not re.fullmatch(rb"\+*\$[^#]*#[0-9a-f]{2}", reply):
            chunk = self.stream.recv(4096)
            if not chunk:
                raise OSError("QEMU closed the GDB stub")
            reply += chunk
        self.stream.sendall(b"+")
        return reply.decode().lstrip("+")[1:-3]

    def run_to(self, address: int, timeout: float) -> str:
        if self.send(f"Z0,{address:x},2") != "OK":
            raise OSError("the GDB stub set no breakpoint")
        self.stream.settimeout(timeout)
        return self.send("c")

    def register(self, number: int) -> int:
        """A core register, r0 to r15, of the stopped target."""
        self.stream.settimeout(TIMEOUT_SECONDS)
        return int.from_bytes(bytes.fromhex(self.send(f"p{number:x}")), "little")


class Recording:
    """What record_to_exit gives: kymo record's output and status, and the
    status the image ends with, None if it did not reach its end."""

    def __init__(self, stdout: str, stderr: str, returncode: int, exit_status: int | None):
        self.stdout, self.stderr, self.returncode, self.exit_status = stdout, stderr, returncode, exit_status


def record_to_exit(qemu: str, machine: str, image: str, host: str, capture: str, end: str = EXIT) -> Recording:
    """Records an image through QEMU's monitor, from its first event to its exit.

    QEMU starts paused until kymo record has started, so that the recording
    holds the image from its first event; the guest runs at the pace of the
    host's clock, so that the passes keep up with it. The guest halts on a
    breakpoint at the function `end`, qemu::exit by default (QEMU would leave
    there), set through QEMU's GDB stub: kymo record reads it all, then it is
    stopped. The status is r0 there, end's first argument.
    """
    end_address = function_address(image, end)
    record_port, gdb_port = free_port(), free_port()
    # -S: paused until kymo record runs. align=on: the guest's clock does not
    # run ahead of the host's.
    target = subprocess.Popen(
        command(qemu, machine, image, "-S", "-icount", "shift=5,align=on,sleep=on", *monitor(record_port),
                "-gdb", f"tcp:127.0.0.1:{gdb_port}"),
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    lines = []
    started = threading.Event()

    def read(stream) -> None:
        for line in stream:
            lines.append(line)
            if line.startswith("record "):
                started.set()
        started.set()

    exit_status = None
    try:
        wait_for(record_port)
        wait_for(gdb_port)
        gdb = Gdb(gdb_port)
        record = subprocess.Popen(
            [host, "record", "--probe", "qemu", "--probe-id", f"127.0.0.1:{record_port}",
             "--elf", image, "--out", capture],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8")
        reader = threading.Thread(target=read, args=(record.stdout,))
        reader.start()
        if started.wait(TIMEOUT_SECONDS) and record.poll() is None:
            try:
                gdb.run_to(end_address, TIMEOUT_SECONDS)
                exit_status = gdb.register(0)
                # kymo record stops on what it last read: passes over the
                # halted guest until one prints nothing new.
                printed = -1
                while printed != len(lines):
                    printed = len(lines)
                    time.sleep(SETTLE_SECONDS)
            except (OSError, TimeoutError) as error:
                print(f"the image did not reach {end}: {error}")
        try:
            record.stdin.write("\n")
            record.stdin.close()
        except OSError:
            pass  # kymo record has stopped already: QEMU left
        record.wait(TIMEOUT_SECONDS)
        reader.join(TIMEOUT_SECONDS)
        stderr = record.stderr.read()
    finally:
        target.kill()
        target.wait()
    return Recording("".join(lines), stderr, record.returncode, exit_status)
