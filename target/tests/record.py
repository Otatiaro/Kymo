#!/usr/bin/env python3
"""Record a running image through QEMU's monitor, and check what was recorded.

    record.py --qemu Q --machine M --image I --host KYMO
              [--lap follows|behind --icount-shift N | --killed running|paused
               | --channels C...]

Runs the image under QEMU with its monitor on a TCP port, records it with
`kymo record --probe qemu` for a few seconds into a capture file, then
checks the output (record.cpp). QEMU starts stopped, and runs once the host
has read the ring a first time: the host sees every event from the first,
however long it takes to start.

The output must show that:

- every index from where recording started to where it stopped is in one
  event or one loss, in order, never both, never twice, and a loss is never
  followed by another;
- every event holds the values its image wrote for its index;
- the recording went through losses, every type, and events whose slots run
  past the end of the ring;
- no writer was reported suspect without --lap: none is held for a lap;
- `kymo decode` of the capture prints exactly what `kymo record` printed:
  they may differ only by the seconds, which are all 0 here (QEMU's
  timestamps all read 0) at the frequency given and kept in the capture.

With --lap, the image holds writers for more than a lap (lap.cpp), and the
`held` events show the ring lapped some while recording. An event may hold
another's bytes only near a suspect line, from a ring before its first index
to its last. With `follows`, the host reads held writers before the lap, but
a loaded machine may still delay a read past it: a suspect line is then
correct, and tolerated. With `behind`, the lap falls between two reads: some
writers must be suspect.

With --killed, the host is killed while recording, without --duration:
the capture has no end record. `kymo decode` must read it up to its last
whole record, say where it was cut, and print what `kymo record` printed up
to there, every index accounted for up to the index it reports. `running`
kills the host amid the traffic, where the capture may end inside a record.
`paused` stops QEMU first, and kills the host once it has made a few passes
over the still ring: the host puts each pass on disk, so the capture must
hold all it printed, and end on a whole record.

With --channels, the image has several rings (member.cpp): the host, given no
--channel, must refuse it and name exactly these, in this order; then each is
recorded and checked by its name, in a run of its own. A comparator on a
number beside the nested ring is named by the same path (members.py).

Which indexes are lost depends on how QEMU and the host interleave, so the
check does not predict them: it checks that the output accounts for each.
"""

import json
import os
import re
import socket
import subprocess
import sys
import tempfile
import threading
import time

import members
from kymo_testlib import TIMEOUT_SECONDS, report, run
from kymo_testlib.elf import read, ring_slots, symbols
from kymo_testlib.qemu import SETTLE_SECONDS, command, free_port, monitor, parser, wait_for

RECORD_SECONDS = "2"
LAP_RECORD_SECONDS = "4"
CLOCK_HZ = "64000000"  # given, so that the capture carries it to kymo decode
TYPES = {"one": 1, "two": 2, "four": 4}  # slots each type takes
LAP_TYPES = {**TYPES, "held": 1}


def resume(port: int, command: str = "cont") -> None:
    """Runs the stopped QEMU, or with "stop" stops it, through its second monitor."""
    with socket.create_connection(("127.0.0.1", port), timeout=TIMEOUT_SECONDS) as monitor:
        replies = monitor.makefile("r")
        replies.readline()  # the greeting
        for command in ("qmp_capabilities", command):
            monitor.sendall(json.dumps({"execute": command}).encode() + b"\n")
            reply = json.loads(replies.readline())
            while "return" not in reply and "error" not in reply:
                reply = json.loads(replies.readline())  # an event
            if "error" in reply:
                raise RuntimeError(f"QEMU refused {command}: {reply['error']}")


def expected_fields(name: str, index: int) -> dict[str, str]:
    if name == "one":
        return {"index": str(index)}
    if name == "two":
        return {"index": str(index), "words": f"[{index + 1},{index + 2},{index + 3}]"}
    words = ",".join(str((index * 10 + k) & 0xFFFFFFFF) for k in range(10))
    return {"index": str(index), "words": f"[{words}]"}


def holds_its_values(name: str, index: int, values: dict[str, str]) -> bool:
    if name == "held":
        return values.keys() == {"index", "lapped"} and values["index"] == str(index)
    return values == expected_fields(name, index)


def check(output: str, slots: int, lap: str | None, board: bool = False) -> list[str]:
    """The checks above, on a ring of `slots`. On a board (board_record.py), the
    timestamps are the cycle counter's: they never go back, instead of all
    reading 0."""
    errors = []
    cycles = 0
    types = LAP_TYPES if lap else TYPES
    lines = output.splitlines()
    if len(lines) < 2 or not lines[0].startswith("record ") or not lines[-1].startswith("end "):
        return ["the output does not run from a record line to an end line"]
    expected = int(lines[0].split()[1])
    events = dict.fromkeys(types, 0)
    losses = across = 0
    previous = None
    suspects = []  # (from, to) of each suspect line
    wrong = []  # (index, line) of each event that does not hold its values
    lapped = []
    for line in lines[1:-1]:
        fields = line.split()
        if fields[0] == "lost":
            start, end = int(fields[1]), int(fields[2])
            if start != expected or end <= start:
                errors.append(f"{line}: expected a loss from {expected}")
            if previous == "lost":
                errors.append(f"{line}: a loss right after a loss")
            previous = "lost"
            losses += 1
            expected = end
            continue
        if fields[0] == "suspect":
            suspects.append((int(fields[1]), int(fields[2])))
            continue
        previous = "event"
        # One index, or the range of the event's slots: "12-13".
        first, _, last = fields[1].partition("-")
        index, name = int(first), fields[4]
        if fields[0] != "event" or name not in types:
            errors.append(f"{line}: not an event of the image")
            continue
        if (int(last) if last else index) - index + 1 != types[name]:
            errors.append(f"{line}: expected {types[name]} slots")
        if board:
            if int(fields[2]) < cycles:
                errors.append(f"{line}: earlier than the event before, at {cycles} cycles")
            cycles = int(fields[2])
        # QEMU has no cycle counter: no cycles, so 0 s at the frequency given.
        elif fields[2:4] != ["0", "0.000000000"]:
            errors.append(f"{line}: expected 0 cycles at 0 s")
        values = dict(field.split("=", 1) for field in fields[5:])
        if index != expected:
            errors.append(f"{line}: expected index {expected}")
        if not holds_its_values(name, index, values):
            wrong.append((index, line))
        elif name == "held":
            lapped.append(int(values["lapped"]))
        events[name] += 1
        across += index % slots + types[name] > slots
        expected = index + types[name]
    end = int(lines[-1].split()[1])
    if expected != end:
        errors.append(f"the events and losses reach {expected}, the recording ends at {end}")
    print(f"events {events}, {losses} losses, {across} across the end of the ring, {len(suspects)} suspect lines, "
          f"{len(wrong)} events not holding their values, lapped from {min(lapped, default=0)} "
          f"to {max(lapped, default=0)}")
    if losses == 0 or across == 0 or 0 in events.values():
        errors.append("the recording did not go through losses, every type and the end of the ring")
    if lap and max(lapped, default=0) == min(lapped, default=0):
        errors.append("no writer was lapped while recording")
    if lap == "behind" and not suspects:
        errors.append("no writer was reported suspect")
    if lap:
        wrong = [(index, line) for index, line in wrong
                 if not any(start - slots <= index < stop for start, stop in suspects)]
    elif suspects:
        errors.append(f"{len(suspects)} suspect lines, the first: from {suspects[0][0]} to {suspects[0][1]}")
    errors += [f"{line}: does not hold the values written for its index" for _, line in wrong]
    return errors


def killed(args, port: int, control: int, capture: str) -> int:
    """Kills the host while it records, then reads the capture it left."""
    # stdin open and silent: the host stops only when killed.
    record = subprocess.Popen(
        [args.host, "record", "--probe", "qemu", "--probe-id", f"127.0.0.1:{port}",
         "--elf", args.image, "--out", capture, "--clock", CLOCK_HZ],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    lines = []
    reader = threading.Thread(target=lambda: lines.extend(record.stdout))
    first = record.stdout.readline()
    if not first.startswith("record "):
        record.kill()
        print(f"kymo record printed {first!r} first")
        return 1
    lines.append(first)
    reader.start()
    resume(control)
    time.sleep(float(RECORD_SECONDS))
    if args.killed == "paused":
        resume(control, "stop")
        time.sleep(SETTLE_SECONDS)
    record.kill()
    record.wait()
    reader.join()
    record.stdin.close()

    errors = []
    replay = run(args.host, "decode", capture)
    cut = re.search(r"cut short at byte (\d+), after index (\d+)", replay.stderr)
    if replay.returncode != 0:
        errors.append(f"kymo decode of the capture failed: {replay.stderr.strip()}")
    elif not cut:
        errors.append(f"kymo decode does not say where the capture was cut: {replay.stderr.strip()}")
    else:
        decoded = replay.stdout.splitlines(keepends=True)
        print(f"kymo record printed {len(lines)} lines, killed; the capture holds {len(decoded)}, "
              f"cut at byte {cut[1]} of {os.path.getsize(capture)}, after index {cut[2]}")
        if decoded != lines[:len(decoded)]:
            errors.append("kymo decode of the capture is not what kymo record printed up to the cut")
        elif args.killed == "paused" and len(decoded) != len(lines):
            errors.append(f"the capture lacks the last {len(lines) - len(decoded)} lines kymo record printed")
        if args.killed == "paused" and int(cut[1]) != os.path.getsize(capture):
            errors.append("the capture of a stopped target ends inside a record")
        errors += check(replay.stdout + f"end {cut[2]}\n", ring_slots(args.image), None)
    return report(errors)


def main() -> int:
    options = parser()
    options.add_argument("--lap", choices=["follows", "behind"])
    options.add_argument("--icount-shift", type=int)
    options.add_argument("--killed", choices=["running", "paused"], help="kill the host while it records")
    options.add_argument("--channels", nargs="+", help="the image's rings, by name")
    args = options.parse_args()

    if not args.channels:
        return recorded(args, None)
    # The ring is chosen before the probe is opened: no target is needed.
    unnamed = run(args.host, "record", "--probe", "qemu", "--probe-id", "127.0.0.1:9", "--elf", args.image)
    errors = watched_nested(args.host, args.image)
    if not unnamed.stderr.strip().endswith(f"choose one with --channel: {', '.join(args.channels)}"):
        errors.append(f"without --channel, kymo record says {unnamed.stderr.strip()}")
    if errors:
        return report(errors)
    return max(recorded(args, channel) for channel in args.channels)


def watched_nested(host: str, image: str) -> list[str]:
    """What is wrong with the curve of app::nest.inner.opened, watched in a capture of SWO alone."""
    elf = read(image)
    nest = next(address for name, address, _, _ in symbols(elf) if name == "_ZN3app4nestE")
    with tempfile.TemporaryDirectory() as directory:
        capture = os.path.join(directory, "watched.kcap")
        with open(capture, "wb") as file:
            file.write(members.capture(elf, nest, [(4, 4, 7, None, None)]))
        stats = run(host, "stats", capture, "--json")
    if stats.returncode != 0:
        return [f"kymo stats failed: {stats.stderr.strip()}"]
    curves = [group["subject"] for group in json.loads(stats.stdout)["groups"] if group["kind"] == "value"]
    return [] if curves == ["app::nest.inner.opened"] else [f"app::nest.inner.opened, watched, is named {curves}"]


def recorded(args, channel: str | None) -> int:
    """Records the image, from the ring `channel` when it has several, and checks what was recorded."""
    port, control = free_port(), free_port()
    target = subprocess.Popen(
        command(args.qemu, args.machine, args.image, "-S", *monitor(port), *monitor(control),
                *(["-icount", f"shift={args.icount_shift},sleep=off"] if args.icount_shift is not None else [])),
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    with tempfile.TemporaryDirectory() as directory:
        capture = os.path.join(directory, "record.kcap")
        try:
            wait_for(port)
            if args.killed:
                return killed(args, port, control, capture)
            record = subprocess.Popen(
                [args.host, "record", "--probe", "qemu", "--probe-id", f"127.0.0.1:{port}",
                 "--elf", args.image, "--duration", LAP_RECORD_SECONDS if args.lap else RECORD_SECONDS,
                 "--out", capture, "--clock", CLOCK_HZ] + (["--channel", channel] if channel else []),
                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
            first = record.stdout.readline()  # printed once the host has read the ring
            if first.startswith("record "):
                resume(control)
            rest, stderr = record.communicate(timeout=TIMEOUT_SECONDS)
            output = first + rest
        finally:
            target.kill()
            target.wait()
        print(stderr.strip())
        if record.returncode != 0:
            print(output[-2000:])
            print("kymo record failed")
            return 1
        # The rings of member.cpp have the same slots; app::own is a counter and its ring.
        slots = ring_slots(args.image, "_ZN3app3ownE") if channel else ring_slots(args.image)
        errors = check(output, slots, args.lap)
        replay = run(args.host, "decode", capture)
        if replay.returncode != 0:
            errors.append(f"kymo decode of the capture failed: {replay.stderr.strip()}")
        elif replay.stdout != output:
            errors.append("kymo decode of the capture differs from what kymo record printed")
    return report(errors)


if __name__ == "__main__":
    sys.exit(main())
