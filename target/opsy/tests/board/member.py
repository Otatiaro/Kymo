#!/usr/bin/env python3
"""Record member.cpp on a NUCLEO-H563ZI through its ST-Link, and check that a
watched member gets its comparator and fires.

    member.py --image I --host KYMO --probe-rs P --probe-id SERIAL --nm NM [--seconds 10]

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

import argparse
import json
import os
import subprocess
import sys
import tempfile
import time

from board import CHIP, read_words

# The member's address is the object's: x, watched_object's only member, sits
# at offset 0. The program cycles x through these, a while apart.
VALUES = (11, 22, 33, 44, 55, 66, 77, 88)
OBJECT = "app::(anonymous namespace)::g_obj"
# A data value on write (MATCH 0b1101, ACTION 0b10) of 4 bytes (DATAVSIZE 2).
SENT_FUNCTION = 0x82D
SENT_MASK = 0xC3F


def run(*arguments: str) -> subprocess.CompletedProcess:
    return subprocess.run(list(arguments), capture_output=True, text=True, encoding="utf-8")


def symbols_of(nm: str, image: str) -> dict:
    result = {}
    for line in run(nm, "-C", image).stdout.splitlines():
        address, _, name = line.split(" ", 2)
        result[name] = int(address, 16)
    return result


def comparator_of(probe_rs: str, probe: str, address: int) -> int | None:
    """The comparator whose DWT_COMPn matches @p address and sends its writes
    as data values, none if no comparator does."""
    words = read_words(probe_rs, probe, 0xE0001020, 16)
    for n in range(4):
        comp, function = words[4 * n], words[4 * n + 2]
        if comp == address and function & SENT_MASK == SENT_FUNCTION:
            return n
    return None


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
    parser = argparse.ArgumentParser()
    parser.add_argument("--image", required=True)
    parser.add_argument("--host", required=True)
    parser.add_argument("--probe-rs", required=True)
    parser.add_argument("--probe-id", required=True)
    parser.add_argument("--nm", required=True)
    parser.add_argument("--seconds", type=int, default=10)
    args = parser.parse_args()

    probe = f"0483:374e:{args.probe_id}"
    for command in ("download", "reset"):
        flashed = run(args.probe_rs, command, "--probe", probe, "--chip", CHIP,
                      *([args.image] if command == "download" else []))
        if flashed.returncode != 0:
            print(flashed.stderr)
            print(f"probe-rs {command} failed")
            return 1
    try:
        symbols = symbols_of(args.nm, args.image)
        watched_at = symbols[OBJECT]
        started_at = symbols["app::(anonymous namespace)::g_dwt_started"]
    except (KeyError, ValueError) as error:
        print(f"the program's symbols could not be read from the image: {error}")
        return 1

    # The program runs right after the reset: wait for its DWT session.
    started = False
    for _ in range(100):
        if read_words(args.probe_rs, probe, started_at, 1) == [1]:
            started = True
            break
        time.sleep(0.1)
    if not started:
        print("the program's DWT session never started")
        return 1

    errors = []
    comparator = comparator_of(args.probe_rs, probe, watched_at)
    if comparator is None:
        errors.append(f"no comparator sends writes to {OBJECT}.x at {watched_at:#x}")
    else:
        print(f"{OBJECT}.x watched by comparator {comparator}")

    with tempfile.TemporaryDirectory() as directory:
        capture = os.path.join(directory, "member.kcap")
        record = subprocess.run(
            [args.host, "record", "--probe", "probe-rs", "--probe-id", probe, "--chip", CHIP,
             "--elf", args.image, "--duration", str(args.seconds), "--swo-only", "--out", capture],
            stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding="utf-8")
        print(record.stderr.strip())
        if record.returncode != 0:
            print("kymo record failed")
            return 1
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
    for error in errors:
        print(error)
    print("RESULT:", "FAIL" if errors else "PASS")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())