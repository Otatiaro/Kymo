"""What the test scripts beside this package share, each piece by two of them at least.

- qemu: an image run, or recorded by the host, under QEMU;
- board: a board flashed, read and recorded through its probe;
- registers: the core's debug registers, by address;
- elf, dwarf: what an image says of its symbols and types.

What a script expects of the host stays in the script: nothing here reads what
the host says.
"""

import subprocess

TIMEOUT_SECONDS = 60


def run(*command: str, timeout: float = TIMEOUT_SECONDS) -> subprocess.CompletedProcess:
    """Runs a command to its end, its output kept, whatever its status."""
    return subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding="utf-8",
                          timeout=timeout)


def report(errors: list[str]) -> int:
    """Prints a test's errors, the first ones, and its verdict; gives its exit status."""
    for error in errors[:20]:
        print(error)
    if len(errors) > 20:
        print(f"... and {len(errors) - 20} more")
    print("RESULT:", "FAIL" if errors else "PASS")
    return 1 if errors else 0
