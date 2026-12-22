"""Keep memory-mapped register accesses on the path counted by the second-start tests."""

import re
import sys
from pathlib import Path

TARGET = Path(__file__).resolve().parents[1]

# Each exception is one complete source line, allowed once in that file.
exceptions = {
    # Forward the accessor's reference, without dereferencing an address.
    ("include/kymo/detail/session_state.hpp", "[[nodiscard, gnu::always_inline]] static std::uint32_t volatile& writable(std::uintptr_t address) noexcept"),
    # Name the type of a lambda's call operator.
    ("include/kymo/detail/session_state.hpp", "std::integral_constant<std::uint32_t, Baud> baud_of(bool (Lambda::*)(session<Baud>) const);"),
    # Read a word of the faulting thread's stack.
    ("include/kymo/fault.hpp", "std::uint32_t const word = *reinterpret_cast<std::uint32_t const volatile*>(start + (n * 4));"),
    # Locate the record's first byte.
    ("include/kymo/kymo.hpp", "auto* const first = reinterpret_cast<std::byte*>(this);"),
    # Locate the event inside the record.
    ("include/kymo/kymo.hpp", "auto* const opened_at = reinterpret_cast<std::byte*>(&event);"),
    # Pass the payload's bytes to the channel.
    ("include/kymo/kymo.hpp", "Trace::channel(on<family_of<Type>>{}).write(record<Type>{reinterpret_cast<std::byte const*>(&payload)});"),
    # Keep the idle instruction, which accesses no memory.
    ("opsy/include/kymo/opsy/hooks.hpp", 'static void idle_wait() { asm volatile("nop"); }'),
    # Convert an ISR function pointer from Zephyr's table.
    ("zephyr/kymo_zephyr.cpp", "handler = reinterpret_cast<handler_t>(_sw_isr_table[number - first_irq].isr);"),
}

# Pointer-to-address conversions are fine. Reject other reinterpretations
# (including pointer aliases), volatile accesses and C-style pointer casts.
forbidden = re.compile(
    r"\b(?:volatile|__volatile__|bit_cast)\b"
    r"|\breinterpret_cast\b(?!\s*<\s*std::uintptr_t\s*>)"
    r"|\(\s*[\w:]+(?:\s+[\w:]+)*\s*\*[\s*]*(?:const\s*)?\)"
)
comments = re.compile(r'//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\])*"', re.S)
pointer_alias = re.compile(r"\busing\s+(\w+)\s*=\s*[^;{}]*\*[^;{}]*;|\btypedef\s+[^;{}]*\*\s*(\w+)\s*;")


def suspect_lines(code):
    patterns = [forbidden]
    # A C-style or functional cast can hide the star behind a local alias.
    for using, typedef in pointer_alias.findall(code):
        name = using or typedef
        patterns.append(re.compile(rf"\(\s*(?:\w+::)*{name}\s*\)|\b{name}\s*\("))
    return sorted({code.count("\n", 0, m.start()) + 1 for pattern in patterns for m in pattern.finditer(code)})


failed = False
for root in ("include", "opsy", "freertos", "zephyr"):
    for path in sorted((TARGET / root).rglob("*")):
        relative = path.relative_to(TARGET)
        if "tests" in relative.parts or relative.as_posix() == "include/kymo/registers.hpp":
            continue
        if path.suffix.lower() not in {".h", ".hpp", ".hh", ".hxx", ".c", ".cpp", ".cc", ".cxx", ".inc", ".inl"}:
            continue
        source = path.read_text(encoding="utf-8")
        lines = source.splitlines()
        code = comments.sub(lambda m: " " + "\n" * m[0].count("\n"), source)
        for number in suspect_lines(code):
            line = lines[number - 1].strip()
            key = (relative.as_posix(), line)
            if key in exceptions:
                exceptions.remove(key)
                continue
            print(f"{relative.as_posix()}:{number}: use the register accessor in registers.hpp: {line}")
            failed = True

sys.exit(failed)
