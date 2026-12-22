"""What an image's DWARF says of its types, by pyelftools: the board tests alone need it."""

import sys
from collections.abc import Iterator
from pathlib import Path

try:
    from elftools.elf.elffile import ELFFile
except ImportError as error:
    requirements = Path(__file__).resolve().parents[2] / "opsy/tests/board/requirements.txt"
    sys.exit(f'Cannot load pyelftools ({error}). Run: "{sys.executable}" -m pip install -r "{requirements}"')


def units(image: str) -> Iterator[list]:
    """The DIEs of each compilation unit."""
    with open(image, "rb") as file:
        for unit in ELFFile(file).get_dwarf_info().iter_CUs():
            yield list(unit.iter_DIEs())


def name_of(die) -> str:
    """The name of a DIE, empty if it has none."""
    attribute = die.attributes.get("DW_AT_name")
    if attribute is None:
        return ""
    return attribute.value.decode() if isinstance(attribute.value, bytes) else str(attribute.value)


def member_offsets(die) -> dict[str, int]:
    """The offset of each data member of a type, by name."""
    offsets = {}
    for child in die.iter_children():
        if child.tag == "DW_TAG_member":
            location = child.attributes.get("DW_AT_data_member_location")
            if location is None:
                raise ValueError(f"{name_of(child)} has no offset")
            offsets[name_of(child)] = location.value
    return offsets
