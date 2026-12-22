#!/usr/bin/env python3
"""Record the record image on a NUCLEO-H743ZI through probe-rs, and check it.

    board_record.py --image I --host KYMO --probe-rs P --probe-id VID:PID:SERIAL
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

import os
import sys
import tempfile

from kymo_testlib import board, report, run
from kymo_testlib.elf import ring_slots
from record import check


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


def main() -> int:
    # The host's report may hold characters a Windows console's code page cannot write.
    sys.stdout.reconfigure(encoding="utf-8")
    parser = board.recording_parser(seconds=5)
    parser.add_argument("--chip", default="STM32H743ZITx")
    args = parser.parse_args()

    slots = ring_slots(args.image)
    board.flash_and_reset(args.probe_rs, args.probe_id, args.image, chip=args.chip)
    with tempfile.TemporaryDirectory() as directory:
        capture = os.path.join(directory, "board.kcap")
        recorded = board.record(args.host, args.probe_id, args.image, args.seconds, capture, chip=args.chip)
        errors = check(recorded.stdout, slots, None, board=True)
        replay = run(args.host, "decode", capture)
        if replay.returncode != 0:
            errors.append(f"kymo decode of the capture failed: {replay.stderr.strip()}")
        elif without_seconds(replay.stdout) != without_seconds(recorded.stdout):
            errors.append("kymo decode of the capture differs from what kymo record printed")
    return report(errors)


if __name__ == "__main__":
    sys.exit(main())
