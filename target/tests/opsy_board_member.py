#!/usr/bin/env python3
"""Record member.cpp on a NUCLEO-H563ZI through its ST-Link, and check that a
watched member gets its comparator and fires.

    opsy_board_member.py --image I --host KYMO --probe-rs P --probe-id VID:PID:SERIAL --nm NM
                         [--seconds 10]

Flashes the image with probe-rs, resets it, and waits for the program to have
its DWT session. Then checks, through the probe and `kymo record --swo-only`:

- a comparator sends writes of g_obj.x, read from the DWT's registers: the
  member got its comparator;
- `kymo stats --json` of the recording holds a value curve of the member, and
  its samples are the values the program wrote: the member fires;
- `kymo check` bounds those samples: a rule at the lowest and the highest
  written value passes, one a step inside either fails.

The program raises no event of its ring, so the recording reads SWO alone and
the DWT's tick dates it (the program calls ticks()): a reference that needs
neither the anchor nor the debug port.
"""

import json
import os
import subprocess
import sys
import tempfile

from kymo_testlib import board, dwarf, report, run
from kymo_testlib.elf import addresses

VALUES = (11, 22, 33, 44, 55, 66, 77, 88)
OBJECT = "app::(anonymous namespace)::g_obj"


def x_offset(image: str) -> int:
    """The offset of x in g_obj, from the image's DWARF, independent of watch()."""
    for dies in dwarf.units(image):
        for die in dies:
            if die.tag == "DW_TAG_structure_type" and dwarf.name_of(die) == "watched_object":
                return dwarf.member_offsets(die)["x"]
    raise KeyError("watched_object")


def comparator_of(probe_rs: str, probe: str, address: int) -> int | None:
    """The comparator whose DWT_COMPn matches @p address and sends its writes
    as data values, none if no comparator does."""
    return next((n for n, (comp, function) in enumerate(board.comparators(probe_rs, probe))
                 if comp == address and board.sends_writes(function)), None)


def check_rules(host: str, capture: str, subject: str, directory: str) -> list[str]:
    errors = []
    low, high = min(VALUES), max(VALUES)
    for rule, status, label in (
        ({"stat": "min", "min": low}, 0, f"min at {low}"),
        ({"stat": "min", "min": low + 1}, 3, f"min one above {low}"),
        ({"stat": "max", "max": high}, 0, f"max at {high}"),
        ({"stat": "max", "max": high - 1}, 3, f"max one below {high}"),
        ({"stat": "count", "min": 16}, 0, "at least 16 samples"),
    ):
        path = os.path.join(directory, f"member-{label.replace(' ', '-')}.json")
        with open(path, "w", encoding="utf-8") as file:
            json.dump({"rules": [{"subject": subject, "metric": "value", **rule}]}, file)
        done = run(host, "check", capture, path)
        if done.returncode != status:
            errors.append(f"kymo check, {label}: status {done.returncode}, {status} expected\n"
                          f"{done.stdout}{done.stderr}")
    return errors


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    parser = board.recording_parser(seconds=10)
    parser.add_argument("--nm", required=True)
    args = parser.parse_args()

    board.flash_and_reset(args.probe_rs, args.probe_id, args.image)
    try:
        symbols = addresses(args.nm, args.image)
        watched_at = symbols[OBJECT] + x_offset(args.image)
        started_at = symbols["app::(anonymous namespace)::g_dwt_started"]
    except (KeyError, ValueError, subprocess.CalledProcessError) as error:
        print(f"the program's symbols could not be read from the image: {error}")
        return 1

    # The program runs right after the reset: wait for its DWT session.
    if not board.wait_for_flag(args.probe_rs, args.probe_id, started_at):
        print("the program's DWT session never started")
        return 1

    errors = []
    comparator = comparator_of(args.probe_rs, args.probe_id, watched_at)
    if comparator is None:
        errors.append(f"no comparator sends writes to {OBJECT}.x at {watched_at:#x}")
    else:
        print(f"{OBJECT}.x at {watched_at:#x} watched by comparator {comparator}")

    with tempfile.TemporaryDirectory() as directory:
        capture = os.path.join(directory, "member.kcap")
        board.record(args.host, args.probe_id, args.image, args.seconds, capture, "--swo-only")
        stats = run(args.host, "stats", capture, "--json")
        if stats.returncode != 0:
            print(stats.stderr)
            print("kymo stats failed")
            return 1
        groups = [group for group in json.loads(stats.stdout)["groups"]
                  if group["kind"] == "value" and "g_obj" in group["subject"] and group["subject"].endswith(".x")]
        if len(groups) != 1:
            errors.append(f"{len(groups)} value curves of the member in the stats, one expected")
        else:
            group = groups[0]
            spread = group["distribution"]
            print(f"{group['count']} samples of {group['subject']}, from {spread['min']['value']} "
                  f"to {spread['max']['value']}")
            if group["metric"] != "value" or group["detail"] is not None:
                errors.append(f"the stats hold it as metric={group['metric']!r}, detail={group['detail']!r}")
            if group["count"] < 16:
                errors.append(f"only {group['count']} samples recorded, at least 16 expected")
            if spread["min"]["value"] != min(VALUES) or spread["max"]["value"] != max(VALUES):
                errors.append(f"the samples run from {spread['min']['value']} to {spread['max']['value']}, "
                              f"not {min(VALUES)} to {max(VALUES)}")
            errors += check_rules(args.host, capture, group["subject"], directory)
    return report(errors)


if __name__ == "__main__":
    sys.exit(main())
