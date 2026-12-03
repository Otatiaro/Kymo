#!/usr/bin/env python3
"""Record the record image on a NUCLEO-H743ZI through probe-rs, and check it.

    board.py --image I --host KYMO --probe-rs P --probe-id VID:PID:SERIAL
             [--chip STM32H743ZITx] [--seconds 5]

Flashes the image (record/record.cpp on board/h743.cpp: both caches on, the
ring in the AXI SRAM, cached write-back), resets it, records it with
`kymo record` for the given time, the cycle counter's frequency measured, and
holds the output to record.py's checks, on a board: every index in one event
or one loss, in order; every event holding the values written for its index,
though the latest of them may be in the data cache only; the timestamps never
going back. Then `kymo decode` of the capture must print what `kymo record`
printed, but the seconds.
"""

import argparse
import os
import subprocess
import sys
import tempfile

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "record"))
import record  # noqa: E402

TIMEOUT_SECONDS = 120


def without_seconds(output: str) -> list[str]:
    """The lines with no seconds: `kymo record` writes `-`, the clock being
    measured only once it stops; `kymo decode` of the capture has it."""
    lines = []
    for line in output.splitlines():
        fields = line.split()
        if fields and fields[0] == "event" and len(fields) > 3:
            del fields[3]
        lines.append(" ".join(fields))
    return lines


def run(command: list[str]) -> subprocess.CompletedProcess:
    return subprocess.run(command, capture_output=True, text=True, timeout=TIMEOUT_SECONDS)


def main() -> int:
    # The host's report may hold characters a Windows console's code page cannot write.
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser()
    parser.add_argument("--image", required=True)
    parser.add_argument("--host", required=True)
    parser.add_argument("--probe-rs", required=True)
    parser.add_argument("--probe-id", required=True)
    parser.add_argument("--chip", default="STM32H743ZITx")
    parser.add_argument("--seconds", type=int, default=5)
    args = parser.parse_args()

    target = ["--probe", args.probe_id, "--chip", args.chip]
    for command in (["download", *target, args.image], ["reset", *target]):
        done = run([args.probe_rs, *command])
        if done.returncode != 0:
            print(done.stderr)
            print(f"probe-rs {command[0]} failed")
            return 1

    with tempfile.TemporaryDirectory() as directory:
        capture = os.path.join(directory, "board.kcap")
        recorded = run([args.host, "record", "--probe", "probe-rs", "--probe-id", args.probe_id,
                        "--chip", args.chip, "--elf", args.image,
                        "--duration", str(args.seconds), "--out", capture])
        print(recorded.stderr.strip())
        if recorded.returncode != 0:
            print(recorded.stdout[-2000:])
            print("kymo record failed")
            return 1
        errors = record.check(recorded.stdout, None, board=True)
        replay = run([args.host, "decode", capture])
        if replay.returncode != 0:
            errors.append(f"kymo decode of the capture failed: {replay.stderr.strip()}")
        elif without_seconds(replay.stdout) != without_seconds(recorded.stdout):
            errors.append("kymo decode of the capture differs from what kymo record printed")
    for error in errors[:20]:
        print(error)
    print("RESULT:", "FAIL" if errors else "PASS")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
