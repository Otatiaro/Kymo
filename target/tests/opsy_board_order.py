#!/usr/bin/env python3
"""Check the anchor takes the least capable comparator, in both orders of
board.cpp's start_swo(): the anchor-first image, built with
-DKYMO_BOARD_ANCHOR_FIRST, and the watch-first one.

    opsy_board_order.py --anchor-first A --watch-first W --probe-rs P --probe-id VID:PID:SERIAL --nm NM

Flashes each image with probe-rs, as opsy_board.py does: download, the debugger's
watchpoint, DWT_CTRL cleared, reset — and checks with opsy_board.py's check_dwt:
the anchor on the least capable comparator, g_position on another, the ITM
and the TPIU sending SWO, the exceptions traced and a tick set. No recording:
the registers and the session's flag are all this checks.
"""

import argparse
import sys

from kymo_testlib import board, report
from opsy_board import check_dwt, flash


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser()
    parser.add_argument("--anchor-first", required=True,
                        help="the image built with -DKYMO_BOARD_ANCHOR_FIRST, anchor() before watch()")
    parser.add_argument("--watch-first", required=True)
    board.add_probe(parser)
    parser.add_argument("--nm", required=True)
    args = parser.parse_args()

    errors = []
    for label, image in (("anchor first", args.anchor_first), ("watch first", args.watch_first)):
        print(f"{label}: {image}")
        if not flash(args.probe_rs, args.probe_id, image):
            errors.append(f"{label}: the board was not flashed")
            continue
        errors += [f"{label}: {error}" for error in check_dwt(args.probe_rs, args.probe_id, args.nm, image)]
    return report(errors)


if __name__ == "__main__":
    sys.exit(main())