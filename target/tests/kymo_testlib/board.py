"""A board flashed and read by probe-rs, and recorded by the host, through its probe.

The probe is named VID:PID:SERIAL everywhere, which is what `probe-rs list`
prints and the only form both probe-rs and `kymo record` take.
"""

import argparse
import re
import subprocess
import sys
import time

from . import run
from .registers import COMPARATORS, DWT_COMP0

CHIP = "STM32H563ZITx"  # the NUCLEO-H563ZI's
PROBE_RS_SECONDS = 120  # at most, for one command


def probe_id(text: str) -> str:
    """The value of --probe-id, refused in any other form."""
    if not re.fullmatch(r"[0-9A-Fa-f]{4}:[0-9A-Fa-f]{4}:.+", text):
        raise argparse.ArgumentTypeError(f"{text!r} is not VID:PID:SERIAL, as `probe-rs list` prints it "
                                         "(0483:374e:<serial number> for an ST-Link V3)")
    return text


def add_probe(parser: argparse.ArgumentParser, required: bool = True) -> None:
    parser.add_argument("--probe-rs", required=required)
    parser.add_argument("--probe-id", required=required, type=probe_id, metavar="VID:PID:SERIAL")


def recording_parser(seconds: int) -> argparse.ArgumentParser:
    """The options of a script that records an image, for `seconds` by default."""
    parser = argparse.ArgumentParser()
    parser.add_argument("--image", required=True)
    parser.add_argument("--host", required=True)
    add_probe(parser)
    parser.add_argument("--seconds", type=int, default=seconds)
    return parser


def control(probe_rs: str, command: str, probe: str, *arguments: str, chip: str = CHIP) -> subprocess.CompletedProcess:
    """One probe-rs command on the board; one that fails is printed."""
    done = run(probe_rs, command, "--probe", probe, "--chip", chip, *arguments, timeout=PROBE_RS_SECONDS)
    if done.returncode != 0:
        print(done.stderr)
        print(f"probe-rs {command} failed")
    return done


def flash_and_reset(probe_rs: str, probe: str, image: str, chip: str = CHIP) -> None:
    """Flashes the image and starts it, or ends the script with status 1."""
    for command, arguments in (("download", [image]), ("reset", [])):
        if control(probe_rs, command, probe, *arguments, chip=chip).returncode != 0:
            sys.exit(1)


def read_words(probe_rs: str, probe: str, address: int, count: int) -> list[int]:
    """count words from the running board, through the debug port."""
    done = run(probe_rs, "read", "--chip", CHIP, "--probe", probe, "b32", hex(address), str(count),
               timeout=PROBE_RS_SECONDS)
    done.check_returncode()
    return [int(word, 16) for line in done.stdout.splitlines() if ":" in line for word in line.split(":")[1].split()]


def wait_for_flag(probe_rs: str, probe: str, address: int) -> bool:
    """Waits for the program, just reset, to write 1 at `address`: False, it never did."""
    for _ in range(100):
        if read_words(probe_rs, probe, address, 1) == [1]:
            return True
        time.sleep(0.1)
    return False


def comparators(probe_rs: str, probe: str) -> list[tuple[int, int]]:
    """Each of the DWT's comparators: DWT_COMPn and DWT_FUNCTIONn."""
    words = read_words(probe_rs, probe, DWT_COMP0, 4 * COMPARATORS)
    return [(words[4 * n], words[4 * n + 2]) for n in range(COMPARATORS)]


def sends_writes(function: int) -> bool:
    """Whether a DWT_FUNCTIONn sends a data value on each write (MATCH 0b1101,
    ACTION 0b10) of 4 bytes (DATAVSIZE 2)."""
    return function & 0xC3F == 0x82D


def record(host: str, probe: str, image: str, seconds: int, capture: str, *options: str,
           chip: str = CHIP) -> subprocess.CompletedProcess:
    """Records the running board into `capture` through probe-rs, and prints the
    host's summary; ends the script with status 1 if it fails."""
    done = run(host, "record", "--probe", "probe-rs", "--probe-id", probe, "--chip", chip, "--elf", image,
               "--duration", str(seconds), *options, "--out", capture, timeout=seconds + PROBE_RS_SECONDS)
    print(done.stderr.strip())
    if done.returncode != 0:
        print(done.stdout[-2000:])
        print("kymo record failed")
        sys.exit(1)
    return done
