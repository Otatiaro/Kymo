#!/usr/bin/env python3
"""Check that a second start() writes nothing, its registers read back.

    second_start.py --image I --probe-rs P --probe-id SERIAL --nm NM

Flashes the image with probe-rs and resets it. The program calls start(), then
clears what it or a session before could have left - DWT_CTRL, the comparators'
registers and functions, ITM_TCR - to their reset values, so that the second
call's effect is read against a clean state. A system reset keeps the DWT's
state, so what the session before left is really there; DWT_CTRL's POSTINIT takes only
with the tick off, so the program turns the tick off before clearing; and each
function's MATCHED, a match of the session before and read-only, clears on
read, so the program empties it with a read before snapshotting. It then
snapshots the registers start() could set - DWT_CTRL, the four comparators'
functions and addresses, DEMCR, ITM_TCR and TPIU's divisor - before calling
start() again, stores the call's result, snapshots them again, and holds.
This reads all of it through the probe, once the program is done, and checks:

- the call returned false, and configure was called once, by the first start();
- the register accessor ran once per snapshot word and never during the call,
  even for a write of the same value;
- the program's before and after snapshots are equal, word for word;
- the probe reads the same values as the program snapshotted: nothing wrote
  them between the call and the read;
- the cleared registers are at their reset values, so the call had a clean
  state to leave alone: DWT_CTRL at 0x40000000 and the functions at 0x58000000,
  0xd0000000, 0x50000000 and 0xf0000000 - the reset values of the Cortex-M33,
  their read-only fields alone surviving the program's clear - and ITM_TCR at
  zero. DEMCR and TPIU's divisor are not cleared: the first start() powers the
  trace through DEMCR and sets the divisor, both covered by the before-after
  equality.
"""

import argparse
import subprocess
import sys
import time

from board import CHIP, read_words

# The registers the program snapshots, by index, at their addresses: DWT_CTRL,
# the four DWT_FUNCTIONs and ITM_TCR among them must be at their reset values.
# The probe reads them live, to check nothing wrote them after the snapshots.
REGISTERS = (0xE0001000, 0xE0001028, 0xE0001038, 0xE0001048, 0xE0001058, 0xE000EDFC, 0xE0000E80, 0xE0040010,
             0xE0001020, 0xE0001030, 0xE0001040, 0xE0001050)
# The reset values of the registers the program clears, by index: the Cortex-M33's
# own (its TRM's DWT register summary), the read-only fields alone surviving the
# clear - DWT_CTRL's comparator count, each function's comparator id. The program
# clears ITM_TCR to zero, where it stays. DEMCR (5) and TPIU's divisor (7) are
# not cleared, and so have no reset value here: the before-after equality covers
# what the first start() left.
RESET = {0: 0x40000000, 1: 0x58000000, 2: 0xD0000000, 3: 0x50000000, 4: 0xF0000000, 6: 0,
         8: 0, 9: 0, 10: 0, 11: 0}


def symbols_of(nm: str, image: str) -> dict:
    result = {}
    for line in subprocess.run([nm, "-C", image], capture_output=True, text=True, encoding="utf-8",
                               check=True).stdout.splitlines():
        address, _, name = line.split(" ", 2)
        result[name] = int(address, 16)
    return result


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser()
    parser.add_argument("--image", required=True)
    parser.add_argument("--probe-rs", required=True)
    parser.add_argument("--probe-id", required=True)
    parser.add_argument("--nm", required=True)
    args = parser.parse_args()

    probe = f"0483:374e:{args.probe_id}"
    flashed = subprocess.run([args.probe_rs, "download", "--probe", probe, "--chip", CHIP, args.image],
                             capture_output=True, text=True, encoding="utf-8")
    if flashed.returncode != 0:
        print(flashed.stderr)
        print("probe-rs download failed")
        return 1
    flashed = subprocess.run([args.probe_rs, "reset", "--probe", probe, "--chip", CHIP],
                             capture_output=True, text=True, encoding="utf-8")
    if flashed.returncode != 0:
        print(flashed.stderr)
        print("probe-rs reset failed")
        return 1
    try:
        found = symbols_of(args.nm, args.image)
        done_at = found["app::(anonymous namespace)::g_done"]
        before_at = found["app::(anonymous namespace)::g_before"]
        after_at = found["app::(anonymous namespace)::g_after"]
        result_at = found["app::(anonymous namespace)::g_result"]
        configured_at = found["app::(anonymous namespace)::g_configure_calls"]
        accesses_at = found["g_accesses"]
        call_at = found["g_call_accesses"]
    except (KeyError, ValueError, subprocess.CalledProcessError) as error:
        print(f"the program's symbols could not be read from the image: {error}")
        return 1

    # The program runs right after the reset: wait for its second snapshot.
    for _ in range(100):
        if read_words(args.probe_rs, probe, done_at, 1) == [1]:
            break
        time.sleep(0.1)
    else:
        print("the program never finished its snapshots")
        return 1
    before = read_words(args.probe_rs, probe, before_at, len(REGISTERS))
    after = read_words(args.probe_rs, probe, after_at, len(REGISTERS))
    total, = read_words(args.probe_rs, probe, accesses_at, 1)
    call, = read_words(args.probe_rs, probe, call_at, 1)
    live = [read_words(args.probe_rs, probe, address, 1)[0] for address in REGISTERS]
    result, = read_words(args.probe_rs, probe, result_at, 1)
    configured, = read_words(args.probe_rs, probe, configured_at, 1)

    errors = []
    print(f"register accesses: {total - call} in snapshots, {call} in the second start()")
    if total - call != 2 * len(REGISTERS):
        errors.append("the access counter did not see exactly one read per snapshot word")
    if call:
        errors.append("the second start() accessed hardware")
    if result != 0:
        errors.append("the second start() returned true")
    if configured != 1:
        errors.append(f"configure was called {configured} times, not once")
    if before != after:
        errors.append(f"the call wrote: before {[hex(word) for word in before]}, after {[hex(word) for word in after]}")
    if live != before:
        errors.append(f"the registers moved after the call: {[hex(word) for word in live]}, "
                      f"{[hex(word) for word in before]} snapshotted")
    at_reset = {index: value for index, value in RESET.items() if before[index] != value}
    if at_reset:
        errors.append(f"a register the program cleared is not at its reset value: "
                      f"{[(index, hex(before[index]), hex(value)) for index, value in at_reset.items()]}")
    print(f"snapshots equal: {before == after}; live equal: {live == before}; result {result}")
    for error in errors:
        print(error)
    print("RESULT:", "FAIL" if errors else "PASS")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
