"""What an image's ELF, 32-bit little-endian, says of its sections and symbols."""

import re
import struct
import subprocess
from collections.abc import Iterator

SLOT_BYTES = 16  # a slot of a kymo::ring, which ring.hpp asserts: the host reads it


def read(image: str) -> bytes:
    with open(image, "rb") as file:
        return file.read()


def sections(elf: bytes) -> list[tuple]:
    """The section headers: name, type, flags, addr, offset, size, link, info, addralign, entsize."""
    start, = struct.unpack_from("<I", elf, 0x20)
    size, count = struct.unpack_from("<HH", elf, 0x2E)
    return [struct.unpack_from("<10I", elf, start + n * size) for n in range(count)]


def symbols(elf: bytes) -> Iterator[tuple[str, int, int, int]]:
    """The symbol table: name, as mangled, value, size, info."""
    headers = sections(elf)
    for _, kind, _, _, offset, size, link, _, _, entry_size in headers:
        if kind != 2:  # SHT_SYMTAB
            continue
        strings = headers[link][4]
        for at in range(offset, offset + size, entry_size):
            name, value, bytes_, info = struct.unpack_from("<IIIB", elf, at)
            start = strings + name
            yield elf[start:elf.index(b"\0", start)].decode(), value, bytes_, info


def ring_slots(image: str, ring: str = "trace_ring") -> int:
    """The slots of a kymo::ring, by its mangled name, from its size: what comes
    before them is smaller than one. A power of two, as ring.hpp asserts:
    anything else is a layout this misreads."""
    sizes = {size for name, _, size, _ in symbols(read(image)) if name == ring}
    slots = sizes.pop() // SLOT_BYTES if len(sizes) == 1 else 0
    if slots < 2 or slots & (slots - 1):
        raise LookupError(f"{image}: no single ring {ring} with a power of two of slots")
    return slots


def addresses(nm: str, image: str) -> dict[str, int]:
    """The address of each symbol of the image, by its demangled name."""
    listing = subprocess.run([nm, "-C", image], capture_output=True, text=True, encoding="utf-8", check=True).stdout
    return {name: int(address, 16) for address, name in re.findall(r"^([0-9a-f]+) \S (.+)$", listing, re.MULTILINE)}
