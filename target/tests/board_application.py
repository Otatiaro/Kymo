#!/usr/bin/env python3
"""Record the FreeRTOS or the Zephyr test application on a NUCLEO-H563ZI
through its ST-Link, and check the trace.

    board_application.py --adapter freertos|zephyr --image I --host KYMO
                         --probe-rs P --probe-id VID:PID:SERIAL [--nm NM] [--seconds 6]

The image is the adapter's application.cpp built for the board, with
KYMO_BOARD. Flashes it with probe-rs and resets the board; the application
waits for the probe 3 s on SysTick before the adapter's first event, which
`kymo record` attaches within, so that the recording starts with it. Records
for the given time through probe-rs (not the stlink backend:
STM32CubeProgrammer, attaching to an STM32H5 even in hot-plug mode, halts the
core and disables every interrupt), then reads application::verdict through the
probe: 1 once the application passed.

Then checks the capture as the adapter's trace script checks QEMU's: the
events against the adapter's and the scenarios', no event lost, the core clock
the board's; kymo decode --meaning's lines against the scenarios' wakes; and
the adapter's board/rules.json with kymo check, which bounds the latencies the
scenarios make on the board.
"""

import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

import freertos_trace
import zephyr_trace
from kymo_testlib import board, report, run
from kymo_testlib.elf import addresses

VERDICT = "application::verdict"
# Each adapter's checks, and its core clock on the board: FreeRTOS's
# configCPU_CLOCK_HZ with KYMO_BOARD, the PLL of Zephyr's devicetree.
ADAPTERS = {"freertos": (freertos_trace, "32000000"), "zephyr": (zephyr_trace, "240000000")}


def main() -> int:
    # The host's report holds ≤ and µ, which a Windows console's code page,
    # where only a board runs this, cannot write.
    sys.stdout.reconfigure(encoding="utf-8")
    parser = board.recording_parser(seconds=6)
    parser.add_argument("--adapter", required=True, choices=ADAPTERS)
    parser.add_argument("--nm", default="arm-none-eabi-nm")
    args = parser.parse_args()
    trace, core_clock = ADAPTERS[args.adapter]
    rules = Path(__file__).resolve().parents[1] / args.adapter / "tests/board/rules.json"

    try:
        address = addresses(args.nm, args.image)[VERDICT]
    except (KeyError, subprocess.CalledProcessError) as error:
        print(f"no {VERDICT} in {args.image}, not built for the board: {error}")
        return 1
    board.flash_and_reset(args.probe_rs, args.probe_id, args.image)

    errors = []
    with tempfile.TemporaryDirectory() as directory:
        capture = os.path.join(directory, "board.kcap")
        record = board.record(args.host, args.probe_id, args.image, args.seconds, capture)
        read = board.control(args.probe_rs, "read", args.probe_id, "b32", hex(address), "1")
        words = read.stdout.split()
        if read.returncode != 0 or not words:
            errors.append(f"probe-rs read of {VERDICT} failed: {read.stderr.strip()}")
        elif int(words[-1], 16) != 1:
            errors.append(f"{VERDICT} is {words[-1]}: the application "
                          + ("did not end" if int(words[-1], 16) == 0 else "failed"))

        decoded = run(args.host, "decode", capture)
        meaning = run(args.host, "decode", capture, "--meaning")
        checked = run(args.host, "check", capture, str(rules))
        if decoded.returncode != 0 or meaning.returncode != 0:
            print(decoded.stderr + meaning.stderr)
            print("kymo decode failed")
            return 1
        errors += trace.check(decoded.stdout, core_clock)
        errors += trace.check_meaning(meaning.stdout)
        print(checked.stdout.strip())
        if checked.returncode != 0:
            errors.append(f"kymo check: exit {checked.returncode} {checked.stderr.strip()}")
        lost = re.search(r"(\d+) slots lost", record.stderr)
        if lost is None or int(lost.group(1)) != 0:
            errors.append(f"slots lost while recording: {lost.group(1) if lost else 'no summary'}")
    return report(errors)


if __name__ == "__main__":
    sys.exit(main())
