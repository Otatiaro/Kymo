"""An image run under QEMU to its own verdict, or recorded there by the host."""

import argparse
import json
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


def command(qemu: str, machine: str, image: str, *options: str, accel: str = "tcg") -> list[str]:
    """QEMU on an image, which talks through semihosting alone. Its buffer of
    translated code takes 64 MiB, not the 1 GiB it reserves by default: tests
    in parallel would exhaust Windows's memory. `accel` takes the accelerator's
    other properties: QEMU heeds one -accel alone."""
    return [qemu, "-accel", f"{accel},tb-size=64", "-machine", machine, "-kernel", image, "-nographic",
            "-semihosting-config", "enable=on,target=native", "-monitor", "none", "-serial", "none", *options]


def passed_output(qemu: str, machine: str, image: str, *options: str, accel: str = "tcg") -> str:
    """Runs the image, with QEMU's further options, and gives what it printed;
    if it did not pass, prints that and ends the script with status 1.

    It passes when QEMU exits with status 0 and the output holds one RESULT
    line, "RESULT: PASS"."""
    try:
        run = subprocess.run(command(qemu, machine, image, *options, accel=accel), stdout=subprocess.PIPE,
                             stderr=subprocess.STDOUT, text=True, timeout=RUN_SECONDS)
    except subprocess.TimeoutExpired as expired:
        print(expired.output or "")
        sys.exit(f"{image} timed out after {RUN_SECONDS} s")
    verdicts = [line for line in run.stdout.splitlines() if "RESULT:" in line]
    if run.returncode != 0 or verdicts != ["RESULT: PASS"]:
        print(run.stdout)
        sys.exit(f"{image} did not pass under QEMU: exit status {run.returncode}, verdicts {verdicts}")
    return run.stdout


class Target:
    """QEMU on an image, with a monitor for `kymo record --probe qemu` at
    `probe_id`, and with `gdb` its GDB stub at `gdb_port`; killed at the end
    of the `with`.

    QEMU chooses the ports and tells them on a control monitor, by which it
    connects here: a port chosen here, then released for QEMU to open, may
    have gone to another test's QEMU meanwhile."""

    def __init__(self, qemu: str, machine: str, image: str, *options: str, gdb: bool = False):
        any_port = "tcp:127.0.0.1:0"
        with socket.create_server(("127.0.0.1", 0)) as server:
            server.settimeout(TIMEOUT_SECONDS)
            self.process = subprocess.Popen(
                command(qemu, machine, image, *options,
                        "-qmp", f"tcp:127.0.0.1:{server.getsockname()[1]}",
                        "-qmp", f"{any_port},server=on,wait=off", *(["-gdb", any_port] if gdb else [])),
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                self.control, _ = server.accept()
                self.control.settimeout(TIMEOUT_SECONDS)
                self.replies = self.control.makefile("r", encoding="utf-8")
                self.replies.readline()  # the greeting
                self.execute("qmp_capabilities")
                # "disconnected:tcp:127.0.0.1:50123,server=on"; the second -qmp is compat_monitor1.
                ports = {device["label"]: re.search(r"tcp:127\.0\.0\.1:(\d+),server", device["filename"])
                         for device in self.execute("query-chardev")}
                self.probe_id = f"127.0.0.1:{ports['compat_monitor1'][1]}"
                self.gdb_port = int(ports["gdb"][1]) if gdb else None
            except BaseException:
                self.__exit__()
                raise

    def execute(self, name: str):
        """What QEMU returns to a command of its monitor: "cont", "stop"."""
        self.control.sendall(json.dumps({"execute": name}).encode() + b"\n")
        reply = json.loads(self.replies.readline())
        while "return" not in reply and "error" not in reply:
            reply = json.loads(self.replies.readline())  # an event
        if "error" in reply:
            raise RuntimeError(f"QEMU refused {name}: {reply['error']}")
        return reply["return"]

    def __enter__(self) -> "Target":
        return self

    def __exit__(self, *_) -> None:
        self.process.kill()
        self.process.wait()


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

    def word(self, address: int) -> int:
        """A word of the stopped target's memory."""
        self.stream.settimeout(TIMEOUT_SECONDS)
        return int.from_bytes(bytes.fromhex(self.send(f"m{address:x},4")), "little")


def ring_address(image: str) -> int:
    """The address of the image's one ring, a variable named *_ring; its write
    index comes first."""
    found = {value for name, value, _, info in elf.symbols(elf.read(image))
             if info & 0xF == 1 and re.search(r"_ring(E|$)", name)}  # STT_OBJECT
    if len(found) != 1:
        raise LookupError(f"{image} has {len(found)} variables *_ring, not one")
    return found.pop()


def next_index(lines: list[str]) -> int:
    """The index after the last event kymo record printed."""
    event = next((line for line in reversed(lines) if line.startswith("event ")), None)
    return int(event.split(" ", 2)[1].split("-")[-1]) + 1 if event else 0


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
    there), set through QEMU's GDB stub: kymo record is stopped once it has
    printed the last event of the ring, whose write index the stub gives. The status is r0 there, end's first argument.
    """
    end_address, write_index = function_address(image, end), ring_address(image)
    lines = []
    started = threading.Event()

    def read(stream) -> None:
        for line in stream:
            lines.append(line)
            if line.startswith("record "):
                started.set()
        started.set()

    exit_status = None
    # -S: paused until kymo record runs. align=on: the guest's clock does not
    # run ahead of the host's.
    with Target(qemu, machine, image, "-S", "-icount", "shift=5,align=on,sleep=on", gdb=True) as target:
        gdb = Gdb(target.gdb_port)
        record = subprocess.Popen(
            [host, "record", "--probe", "qemu", "--probe-id", target.probe_id,
             "--elf", image, "--out", capture],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8")
        reader = threading.Thread(target=read, args=(record.stdout,))
        reader.start()
        if started.wait(TIMEOUT_SECONDS) and record.poll() is None:
            try:
                gdb.run_to(end_address, TIMEOUT_SECONDS)
                exit_status = gdb.register(0)
                # kymo record stops on what it last read, which may be nothing
                # yet on a loaded machine.
                written, deadline = gdb.word(write_index), time.monotonic() + TIMEOUT_SECONDS
                while next_index(lines) != written:
                    if time.monotonic() > deadline:
                        raise TimeoutError(f"kymo record printed up to index {next_index(lines)} of {written}")
                    time.sleep(0.01)
            except (OSError, TimeoutError) as error:
                print(f"{end} not reached, or not all recorded: {error}")
        try:
            record.stdin.write("\n")
            record.stdin.close()
        except OSError:
            pass  # kymo record has stopped already: QEMU left
        record.wait(TIMEOUT_SECONDS)
        reader.join(TIMEOUT_SECONDS)
        stderr = record.stderr.read()
    return Recording("".join(lines), stderr, record.returncode, exit_status)
