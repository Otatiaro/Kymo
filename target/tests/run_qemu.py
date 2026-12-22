#!/usr/bin/env python3
"""Run a test image under QEMU.

    run_qemu.py --qemu Q --machine M --image I [--icount-shift N]

The image reports its own verdict through semihosting, as a line
"RESULT: PASS" or "RESULT: FAIL". It passes when QEMU exits with status 0 and
the output holds one RESULT line, "RESULT: PASS"; anything else, a hang or a
crash included, is a failure. With --icount-shift, QEMU runs
deterministically, each instruction taking 2^N ns of virtual time.

The scripts that compare what an image reports import passed_output from here.
"""

import argparse
import subprocess
import sys

TIMEOUT_SECONDS = 300


def passed_output(qemu: str, machine: str, image: str, *options: str) -> str:
    """Runs the image, with QEMU's further options, and gives what it printed;
    if it did not pass, prints that and ends the script with status 1."""
    command = [
        qemu, "-machine", machine, "-kernel", image, "-nographic",
        "-semihosting-config", "enable=on,target=native", "-monitor", "none", "-serial", "none", *options,
    ]
    try:
        run = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                             text=True, timeout=TIMEOUT_SECONDS)
    except subprocess.TimeoutExpired as expired:
        print(expired.output or "")
        sys.exit(f"{image} timed out after {TIMEOUT_SECONDS} s")
    verdicts = [line for line in run.stdout.splitlines() if "RESULT:" in line]
    if run.returncode != 0 or verdicts != ["RESULT: PASS"]:
        print(run.stdout)
        sys.exit(f"{image} did not pass under QEMU: exit status {run.returncode}, verdicts {verdicts}")
    return run.stdout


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
