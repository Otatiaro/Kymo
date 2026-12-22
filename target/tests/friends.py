"""Each public friend declaration must have a matching standalone forgery test."""

import re
import sys
from collections import Counter
from pathlib import Path

target = Path(__file__).resolve().parents[1]
state = "detail/session_state"
# Header, forgery, declarations covered (including repeated grants to the same friend).
cases = [
    ("ring", "RING_INSPECTOR"),
    ("control", "CONTROL_INSPECTOR"),
    ("dwt", "SESSION_INSPECTOR"),
    ("dwt", "SESSION_STATE_INSPECTOR"),
    ("registers", "REGISTER_INSPECTOR"),
    ("registers", "SESSION_STATE", "class kymo::dwt::detail::session_state"),
    ("registers", "COUNTER", "void kymo::enable_cycle_counter()"),
    ("registers", "WORD", "std::uint32_t word_at(std::uintptr_t address) noexcept"),
    ("ring", "ANCHOR", "std::uintptr_t detail::anchor_address(ring<S, C> const&) noexcept"),
    ("control", "ENABLE", "void kymo::enable()"),
    ("control", "DISABLE", "void kymo::disable()"),
    ("control", "FREEZE", "void kymo::freeze()"),
    ("fault", "FAULT", "fault capture_fault(void const* frame, std::uint32_t exc_return) noexcept"),
    ("fault", "FAULT_STACK", "fault capture_fault(void const* frame, std::uint32_t exc_return, task_stack stack) noexcept"),
    ("fault", "FAULT_WITHOUT_TASK", "fault capture_fault_without_task(void const* frame, std::uint32_t exc_return) noexcept"),
    ("kymo", "TRACER", "struct tracer", "tracer"),
    ("kymo", "TRACE", "Trace"),
    ("kymo", "RING", "class ring"),
    (state, "SESSION", "class ::kymo::dwt::session"),
    (state, "START", "bool ::kymo::dwt::start(Configure const& configure)", "bool start(Configure const& configure)"),
]


def grants():
    for root in [target / "include", *target.glob("*/include")]:
        for path in root.rglob("*"):
            if not path.is_file():
                continue
            code = re.sub(r'//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\])*"', " ", path.read_text(encoding="utf-8"), flags=re.S)
            for match in re.finditer(r"\bfriend\b([^;]*)(?:;|$)", code):
                yield path.relative_to(target).as_posix(), " ".join(match[1].split())


if __name__ == "__main__":
    if sys.argv[1:] == ["--list"]:
        print(";".join(f"{header}:{variant}" for header, variant, *_ in cases))
    else:
        expected = Counter((f"include/kymo/{header}.hpp", grant)
                           for header, _, *declarations in cases for grant in declarations)
        actual = Counter(grants())
        if actual != expected:
            sys.exit(f"Missing forgery tests: {actual - expected}\nStale tests: {expected - actual}")
