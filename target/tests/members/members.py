#!/usr/bin/env python3
"""Compare how the host names and reads the watched members of a static
object, from the image's DWARF, with what members.cpp declares.

    members.py --image I --host KYMO --nm NM

Writes captures of SWO alone (the format of host/src/capture.rs) that hold
the image's ELF, a DWT whose comparators watch members of members::axis, and
a stream that carries one data value through each comparator between the
DWT's ticks. `kymo stats --json` on each capture must give one value group
per comparator, named `members::axis.<member>` and read as the member's type:
signed or not, a float, members of a base class included, the member at
offset 0 by its own name. A bit-field is no member: its word is named by the
object and its offset, and read unsigned.
"""

import argparse
import json
import os
import struct
import subprocess
import sys
import tempfile

TIMEOUT_SECONDS = 60

# DWT_DEVARCH of an ARMv8-M DWT; DWT_CTRL's CYCEVTENA and CYCTAP: a tick
# every 1024 cycles.
DEVARCH = 0x4770_1A02
TICKING = 1 << 22 | 1 << 9
PERIOD = 1024
# DWT_FUNCTIONn on ARMv8-M: a data value on each write, of 2^log2 bytes.
WRITE_VALUE = 0b1101
DATA_VALUE_PACKET = 0b10
CLOCK = 1_000_000

# Each capture: the members it watches, at most four (the comparators a data
# value packet can name), as (offset, size, bits sent, curve, value read).
CAPTURES = [
    [
        (0, 1, 0x05, "members::axis.flags", 5),
        (1, 1, 0xFE, "members::axis.mode", -2),
        (2, 2, 0xFFFB, "members::axis.current", -5),
        (4, 4, 0x8000_0007, "members::axis.steps", 0x8000_0007),
    ],
    [
        (8, 4, 0x3FC0_0000, "members::axis.speed", 1.5),
        (12, 4, 0x0000_0003, "members::axis+0xc", 3),
    ],
]


def run(args: list[str]) -> subprocess.CompletedProcess:
    return subprocess.run(args, capture_output=True, text=True, encoding="utf-8", timeout=TIMEOUT_SECONDS)


def address_of(nm: str, image: str, name: str) -> int:
    """The address of the object `name`, demangled, in the image."""
    symbols = run([nm, "-C", image])
    for line in symbols.stdout.splitlines():
        words = line.split(maxsplit=2)
        if len(words) == 3 and words[2] == name:
            return int(words[0], 16)
    raise SystemExit(f"{image}: no symbol {name}")


def stamp(cycles: int) -> bytes:
    """A local timestamp `cycles` after the packet before."""
    delta, out = cycles - 1, bytearray([0xC0])
    while True:
        low, delta = delta & 0x7F, delta >> 7
        if delta == 0:
            return bytes(out + bytes([low]))
        out.append(0x80 | low)


def value(comparator: int, bits: int, size: int) -> bytes:
    """A data value of `size` bytes sent through `comparator`."""
    code = {1: 1, 2: 2, 4: 3}[size]
    discriminator = 0x10 | comparator << 1 | 1
    return bytes([discriminator << 3 | 0b100 | code]) + bits.to_bytes(4, "little")[:size]


TICK = bytes([0x05, 1 << 5])  # an event counter packet, CYC: the DWT's tick


def capture(elf: bytes, base: int, watches: list) -> bytes:
    """A capture of SWO alone: the ELF, the DWT, one read of the stream."""
    out = bytearray(b"KYMOCAP\0")
    out += struct.pack("<IIQH", 1, 0, CLOCK, 0)  # version, first index, clock, no channel
    out += struct.pack("<BI", 1, len(elf)) + elf
    ctrl = len(watches) << 28 | TICKING
    out += struct.pack("<BIIIB", 6, DEVARCH, ctrl, 2_000_000, len(watches))
    for offset, size, _, _, _ in watches:
        function = WRITE_VALUE | DATA_VALUE_PACKET << 4 | (size.bit_length() - 1) << 10
        out += struct.pack("<III", base + offset, 0, function)
    step = 100
    stream = bytearray(TICK + stamp(1))
    for comparator, (_, size, bits, _, _) in enumerate(watches):
        stream += value(comparator, bits, size) + stamp(step)
    stream += TICK + stamp(PERIOD - step * len(watches)) + TICK + stamp(PERIOD)
    out += struct.pack("<BQI", 7, 0, len(stream)) + stream
    out += struct.pack("<BI", 4, 0)
    return bytes(out)


def same(found, wanted) -> bool:
    if isinstance(wanted, int):
        return isinstance(found, int) and found == wanted
    return isinstance(found, float) and found == wanted


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--image", required=True)
    parser.add_argument("--host", required=True)
    parser.add_argument("--nm", required=True)
    args = parser.parse_args()

    with open(args.image, "rb") as file:
        elf = file.read()
    base = address_of(args.nm, args.image, "members::axis")
    errors = []
    with tempfile.TemporaryDirectory() as directory:
        for n, watches in enumerate(CAPTURES):
            path = os.path.join(directory, f"members-{n}.kymo")
            with open(path, "wb") as file:
                file.write(capture(elf, base, watches))
            stats = run([args.host, "stats", path, "--json"])
            if stats.returncode != 0:
                errors.append(f"kymo stats --json failed: {stats.stderr.strip()}")
                continue
            groups = {group["subject"]: group for group in json.loads(stats.stdout)["groups"]
                      if group["kind"] == "value"}
            wanted = {curve: read for _, _, _, curve, read in watches}
            if sorted(groups) != sorted(wanted):
                errors.append(f"stats: curves {sorted(groups)}, members.cpp has {sorted(wanted)}")
                continue
            for curve, read in wanted.items():
                group = groups[curve]
                found = group["distribution"]["min"]["value"] if group["count"] == 1 else None
                if not same(found, read):
                    errors.append(f"stats {curve}: {group['count']} samples, {found}, members.cpp sends {read}")

    if errors:
        print("\n".join(errors))
        return 1
    print(f"{sum(len(watches) for watches in CAPTURES)} watched members named and read as the DWARF says")
    return 0


if __name__ == "__main__":
    sys.exit(main())
