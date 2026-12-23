#!/usr/bin/env python3
"""Run a test image under QEMU.

    run_qemu.py --qemu Q --machine M --image I [--icount-shift N]

The image reports its own verdict through semihosting, as a line
"RESULT: PASS" or "RESULT: FAIL". It passes when QEMU exits with status 0 and
the output holds one RESULT line, "RESULT: PASS"; anything else, a hang or a
crash included, is a failure. With --icount-shift, QEMU runs
deterministically, each instruction taking 2^N ns of virtual time.
"""

import argparse
import sys

from kymo_testlib.qemu import passed_output


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--qemu", required=True)
    parser.add_argument("--machine", required=True)
    parser.add_argument("--image", required=True)
    parser.add_argument("--icount-shift", type=int)
    args = parser.parse_args()

    icount = [] if args.icount_shift is None else ["-icount", f"shift={args.icount_shift},sleep=off"]
    print(passed_output(args.qemu, args.machine, args.image, *icount))
    return 0


if __name__ == "__main__":
    sys.exit(main())
