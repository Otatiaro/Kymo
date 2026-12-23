#!/usr/bin/env python3
"""Record a program that faults on a NUCLEO-H563ZI through its ST-Link, and
check the fault the host decodes.

    opsy_board_fault.py --image I --host KYMO --probe-rs P --probe-id VID:PID:SERIAL
                        [--seconds 5] [--without-task]

Flashes the image with probe-rs, resets it, and records it with `kymo record`
through probe-rs for the given time, long enough for the fault to come under
the recording: fault.cpp's worker faults after its hundred samples. With
--without-task, fault_free.cpp faults three calls into opsy_test_main itself,
three seconds in, before any task has started. Then checks that:

- `kymo decode --meaning` gives one fault, a precise BusFault at the sensor's
  address, its pc at a source line of read_sensor, where the faulting load is:
  in the worker task, its probable callers measure then worker; or without a
  task, `context=unknown` and no `task=` field, on the main stack, its probable
  callers measure then touch;
- the fault is the last event of the capture: the application froze the
  trace in its handler, and nothing followed;
- `kymo stats` counts one fault;
- `kymo check` fails on a rule of no fault, and passes on a rule of one.
"""

import json
import os
import re
import sys
import tempfile
from pathlib import Path

from kymo_testlib import board, report, run
from opsy_levels import callers

SOURCES = Path(__file__).resolve().parents[1] / "opsy/tests/board"
# Of each program: its source, what its fault line must hold, besides what
# both do, and its probable callers.
IN_TASK = ("fault.cpp", [
    (r" task=app::\(anonymous namespace\)::g_worker ", "not in the worker task"),
    (r" stack=psp ", "not on the process stack"),
], ["measure", "worker"])
WITHOUT_TASK = ("fault_free.cpp", [
    (r" context=unknown ", "not the core's context, a task's or a handler's"),
    (r" stack=msp ", "not on the main stack, where a fault before any task is"),
], ["measure", "touch"])
BOTH = [
    (r" bits=PRECISERR,BFARVALID ", "not a precise BusFault"),
    (r" bfar=0xf0000000 ", "not at the sensor's address"),
]


def body(source: str) -> range:
    """The lines of read_sensor's body in the source, braces included: the
    faulting load is one of them, by the line the compiler gave it."""
    lines = (SOURCES / source).read_text(encoding="utf-8").splitlines()
    start = next(n for n, line in enumerate(lines) if "read_sensor()" in line and "noinline" in line) + 1
    end = next(n for n in range(start, len(lines)) if lines[n] == "}") + 1
    return range(start + 1, end + 1)


def last_event(decoded: str) -> int | None:
    """The index of the last event kymo decode prints."""
    events = [re.match(r"event (\d+)", line) for line in decoded.splitlines() if line.startswith("event ")]
    return int(events[-1].group(1)) if events else None


def check_fault(meaning: str, last: int | None, program: tuple) -> list[str]:
    source, expected, expected_callers = program
    faults = [line for line in meaning.splitlines() if line.startswith("fault ")]
    if len(faults) != 1:
        return [f"{len(faults)} fault lines, one expected"]
    line = faults[0]
    print(line)
    errors = []
    at = re.search(r"^fault at=(\d+) ", line)
    if not at or last is None or int(at.group(1)) != last:
        errors.append(f"the fault is not the last event ({last}): something followed the freeze")
    # No task on the core: the fault's context is the core's, unknown, not a
    # task's. A `task=` field would mean the fault happened in a task.
    if program is WITHOUT_TASK and "task=" in line:
        errors.append(f"the fault names a task: {line}")
    errors += [f"the fault: {why}" for pattern, why in expected + BOTH if not re.search(pattern, line)]
    pc = re.search(r" pc=0x[0-9a-f]+ \(app::\(anonymous namespace\)::read_sensor\+0x[0-9a-f]+ at [^)]*"
                   + re.escape(source) + r":(\d+)\)", line)
    lines = body(source)
    if not pc or int(pc.group(1)) not in lines:
        errors.append(f"the fault: pc not in read_sensor, {source}:{lines.start}-{lines.stop - 1}")
    if "frame=" in line:
        errors.append("the fault: its frame flagged")
    if callers(line)[:2] != expected_callers:
        errors.append(f"the fault: probable callers {callers(line)}, expected {' then '.join(expected_callers)}")
    return errors


def check_rules(host: str, capture: str, directory: str) -> list[str]:
    errors = []
    for most, status in ((0, 3), (1, 0)):
        rules = os.path.join(directory, f"faults-{most}.json")
        with open(rules, "w", encoding="utf-8") as file:
            json.dump({"rules": [{"capture": "faults", "max": most}]}, file)
        done = run(host, "check", capture, rules)
        if done.returncode != status:
            errors.append(f"kymo check, at most {most} fault: status {done.returncode}, {status} expected")
    return errors


def main() -> int:
    # The host's report holds ≤ and µ, which a Windows console's code page,
    # where only a board runs this, cannot write.
    sys.stdout.reconfigure(encoding="utf-8")
    parser = board.recording_parser(seconds=5)
    parser.add_argument("--without-task", action="store_true", help="the image is fault_free.cpp's")
    args = parser.parse_args()
    program = WITHOUT_TASK if args.without_task else IN_TASK

    board.flash_and_reset(args.probe_rs, args.probe_id, args.image)
    with tempfile.TemporaryDirectory() as directory:
        capture = os.path.join(directory, Path(program[0]).stem + ".kcap")
        board.record(args.host, args.probe_id, args.image, args.seconds, capture)
        decoded = run(args.host, "decode", capture)
        meaning = run(args.host, "decode", capture, "--meaning")
        stats = run(args.host, "stats", capture, "--json")
        if any(done.returncode != 0 for done in (decoded, meaning, stats)):
            print(decoded.stderr + meaning.stderr + stats.stderr)
            print("kymo decode or stats failed")
            return 1
        errors = check_fault(meaning.stdout, last_event(decoded.stdout), program)
        counted = json.loads(stats.stdout)["faults"]
        if counted != 1:
            errors.append(f"kymo stats counts {counted} faults, one expected")
        errors += check_rules(args.host, capture, directory)
    return report(errors)


if __name__ == "__main__":
    sys.exit(main())
