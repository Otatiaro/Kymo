#!/usr/bin/env python3
"""Record a running image through QEMU's monitor, and check that pointer
fields are named from the ELF.

    symbols.py --qemu Q --machine M --image I --host KYMO

Runs the image under QEMU, records it with `kymo record --probe qemu` for a
few seconds, then checks that every event prints one of the values its image
wrote (symbols.cpp), named as the host names them: a task control block by
its task, a member mutex by its object and offset, a handler by its function,
and an address in no symbol in hexadecimal; and that every value was seen.
"""

import subprocess
import sys

from kymo_testlib import report, run
from kymo_testlib.qemu import Target, parser

RECORD_SECONDS = "2"

EXPECTED = {
    "task_started": [
        {"task": "app::first_task"},
        {"task": "app::second_task"},
    ],
    "mutex_taken": [
        {"mutex": "app::lock", "owner": "app::first_task"},
        {"mutex": "app::uart+0x4", "owner": "app::second_task"},
    ],
    "notify": [{"condition": "app::ready"}],
    "isr_enter": [{"handler": "app::timer_handler"}],
    "unnamed": [{"outside": "0x40000000", "null": "0x00000000"}],
}


def check(output: str) -> list[str]:
    errors = []
    seen = set()
    for line in output.splitlines():
        fields = line.split()
        if fields[0] != "event":
            continue
        name = fields[4]
        values = dict(field.split("=", 1) for field in fields[5:])
        if values not in EXPECTED.get(name, []):
            errors.append(f"{line}: expected one of {EXPECTED.get(name)}")
            continue
        seen.add((name, EXPECTED[name].index(values)))
    for name, variants in EXPECTED.items():
        for n, values in enumerate(variants):
            if (name, n) not in seen:
                errors.append(f"never recorded: {name} {values}")
    print(f"{len(seen)} of {sum(map(len, EXPECTED.values()))} values seen")
    return errors


def main() -> int:
    args = parser().parse_args()

    with Target(args.qemu, args.machine, args.image) as target:
        record = run(args.host, "record", "--probe", "qemu", "--probe-id", target.probe_id,
                     "--elf", args.image, "--duration", RECORD_SECONDS)
    print(record.stderr.strip())
    if record.returncode != 0:
        print(record.stdout[-2000:])
        print("kymo record failed")
        return 1
    return report(check(record.stdout))


if __name__ == "__main__":
    sys.exit(main())
