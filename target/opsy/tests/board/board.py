#!/usr/bin/env python3
"""Record board.cpp on a NUCLEO-H563ZI through its ST-Link, and check the trace.

    board.py --image I --host KYMO --probe-rs P --probe-id SERIAL [--seconds 30] [--interrupts-on-swo]

Flashes the image with probe-rs, records it with `kymo record` for the given
time through probe-rs, the cycle counter's frequency measured, and decodes the
capture. Not through the stlink backend: STM32CubeProgrammer, attaching to an
STM32H5 even in hot-plug mode, halts the core and disables every interrupt.
Then checks, besides trace.py's checks of the events and of `kymo stats`
against oracle.py, here with real durations and the middle half cutting
instances, the application's `sampling` durations among them, bounded by
`kymo check` rules:

- that interrupts nest: every entry of the nested handler is inside the
  timer's, and every timer period has one;
- that every interval between two timer entries is one period: none missed,
  none taken twice. An entry is late by what masks the timer when it fires,
  OpSy's kernel and the sampler's lock, which the intervals' spread shows;
- that the intervals average 8000 cycles within 0.1: the core and the timer
  run on the same HSE, so the period holds a whole number of cycles, which
  checks the timer;
- that they average the nominal millisecond within 1e-4 in the seconds Kymo
  gives, which checks Kymo's measure of the clock against the HSE, which the
  ST-Link derives from its crystal. That measure holds while the probe keeps
  up with the ring: at the default 24 MHz of SWD it repeats within 1e-7; at
  4 MHz, where the ring overtakes the probe, it strays by up to 2.4e-4;
- that no slot is lost: at 24 MHz the probe reads several times what the
  board writes, so a loss is the host falling behind;
- that the setpoints' half sine runs from 0 to its peak, and that `kymo check`
  bounds its excursion: a rule at the lowest and the highest position decoded
  passes, one a micrometre inside either fails;
- that kymo::dwt configured the data trace, read from the registers after the
  reset: the anchor on slot 0's timestamp word through the least capable
  comparator, g_position on another, the ITM and the TPIU sending SWO at
  8 MBd, the exceptions traced and a tick every 16384 cycles. The comparators keep their functions
  across the reset: what the run before left is freed, and a debugger's
  watchpoint, written before the reset, is kept.

With --interrupts-on-swo, for the image built with
KYMO_BOARD_INTERRUPTS_ON_SWO, which disables the interrupts family: that the
ring holds no event of it, the nesting and the timer's period read from the
exception packets SWO dates, in cycles, and that the sampler's wakes within
SWO's coverage are caused by the timer's handler, which only SWO traces, but
no more than the ones `decode --meaning` says a delayed timestamp leaves
uncertain.
"""

import argparse
import bisect
import json
import os
import re
import subprocess
import sys
import tempfile

try:
    from elftools.elf.elffile import ELFFile
except ImportError as error:
    requirements = os.path.join(os.path.dirname(os.path.abspath(__file__)), "requirements.txt")
    sys.exit(f'Cannot load pyelftools ({error}). Run: "{sys.executable}" -m pip install -r "{requirements}"')

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "trace"))
from trace import DEFAULT_FAMILIES, SAMPLING, parse, check, check_rules, check_stats, interrupt_names  # noqa: E402
from oracle import interrupt_name, nest, swo  # noqa: E402

CHIP = "STM32H563ZITx"
TICK_FIELDS = (1 << 22) | (1 << 9) | (0xF << 1)  # DWT_CTRL's CYCEVTENA, CYCTAP, POSTPRESET
PERIOD = 1e-3  # seconds
PERIOD_CYCLES = 8000  # of the core's 8 MHz
TIMER = "app::(anonymous namespace)::timer_isr"
NESTED = "app::(anonymous namespace)::nested_isr"
SETPOINT = "app::(anonymous namespace)::setpoint"
SAMPLER = "app::(anonymous namespace)::g_sampler"
# A wake line of `kymo decode --meaning`; names may hold spaces.
WAKE = re.compile(r"wake at=(?P<at>\S+) task=(?P<task>.+) reason=(?P<reason>\S+) cause=(?P<cause>.+)")
# TIM2 and TIM3's line, by exception number.
TIMER_EXCEPTION = 16 + 45
NESTED_EXCEPTION = 16 + 46
PEAK = 10000  # micrometres
# A debugger's watchpoint on the most capable comparator, 3, which the system
# reset keeps: a write to the flash's last word, which never comes, raises a
# debug event (MATCH 0b0101, ACTION 0b01, 4 bytes).
WATCHPOINT_COMPARATOR = 3
WATCHPOINT_ADDRESS = 0x081FFFFC
WATCHPOINT_FUNCTION = 0x815
WATCHPOINT = ["b32", hex(0xE0001020 + 16 * WATCHPOINT_COMPARATOR),
              hex(WATCHPOINT_ADDRESS), "0", hex(WATCHPOINT_FUNCTION)]


def check_board(output: str) -> list[str]:
    """Nesting and the timer's period, from the decoded output (with seconds)."""
    errors = []
    open_isrs = []
    entries = []  # (seconds, after a loss)
    nested = lost = 0
    timer_open_nested = None  # nested entries in the timer entry still open
    unnested = 0
    for line, name, fields in parse(output):
        if name is None:
            open_isrs, lost = [None], lost + 1
            timer_open_nested = None
            continue
        values = dict(fields)
        handler = values.get("handler")
        if name.endswith("::isr_enter"):
            if handler == TIMER:
                words = line.split()
                entries.append((int(words[2]), float(words[3]), lost))
                timer_open_nested = 0
            elif handler == NESTED:
                nested += 1
                if open_isrs and open_isrs[-1] == TIMER:
                    timer_open_nested += 1
                elif open_isrs != [None]:
                    errors.append(f"{line}: not nested in {TIMER}, open: {open_isrs}")
            open_isrs.append(handler)
        elif name.endswith("::isr_exit") and open_isrs and open_isrs != [None]:
            open_isrs.pop()
            if handler == TIMER and timer_open_nested is not None:
                if timer_open_nested != 1:
                    unnested += 1
                timer_open_nested = None
    if unnested:
        errors.append(f"{unnested} timer periods without exactly one nested interrupt")
    if nested == 0:
        errors.append("no nested interrupt recorded")
    if len(entries) < 2:
        return errors + [f"{len(entries)} timer interrupts recorded"]
    # Each entry's period: an interval is one period, or across a loss a whole
    # number of them, each rounded on its own, where the drift a wrong period
    # makes is far below half a period.
    strays = 0
    index = [0]
    intervals = []
    for (cycles_a, _, lost_a), (cycles_b, _, lost_b) in zip(entries, entries[1:]):
        periods = round((cycles_b - cycles_a) / PERIOD_CYCLES)
        if periods != 1 and (lost_a == lost_b or periods == 0):
            strays += 1
        elif lost_a == lost_b:
            intervals.append(cycles_b - cycles_a)
        index.append(index[-1] + max(periods, 1))
    if strays:
        errors.append(f"{strays} intervals between timer interrupts are not one period")
    # The period is the slope of the entries against their period, fitted over
    # the whole recording: an entry's lateness weighs on it as little as it can.
    # Not the span over a rounded number of periods, a rounding that would
    # absorb any error under half a period over the span.
    cycles = slope(index, [entry[0] for entry in entries])
    seconds = slope(index, [entry[1] for entry in entries])
    deviation = seconds / PERIOD - 1
    print(f"{len(entries)} timer interrupts over {index[-1]} periods, {nested} nested; intervals of "
          f"{min(intervals, default=0)} to {max(intervals, default=0)} cycles; period {cycles:.4f} cycles, "
          f"{seconds * 1e3:.7f} ms ({deviation:+.2e})")
    # The timer counts the core's clock: the period is a whole number of cycles.
    if abs(cycles - PERIOD_CYCLES) > 0.1:
        errors.append(f"the timer's period is {cycles:.4f} cycles, not {PERIOD_CYCLES}")
    if abs(deviation) > 1e-4:
        errors.append(f"the timer's period deviates by {deviation:+.2e} from {PERIOD} s")
    return errors


def check_board_swo(decoded: str, meaning: str, uncertain: int, timer_name: str) -> list[str]:
    """Nesting and the timer's period from the exception packets SWO dates, in
    cycles, within its coverage; and the sampler's wakes within the coverage:
    caused by the timer's handler, named `timer_name`, but no more than the
    `uncertain` ones a delayed timestamp leaves in doubt."""
    errors = []
    covered, _, packets = swo(decoded)
    lines, contradictions = nest(covered, packets)
    if contradictions:
        errors.append(f"{len(contradictions)} exception packets contradict the nesting")
    timers = sorted((since, to) for number, since, to, *_ in lines if number == TIMER_EXCEPTION)
    nested = sorted((since, to) for number, since, to, *_ in lines if number == NESTED_EXCEPTION)
    # The nested spans whose entry falls within each timer span, found by entry.
    nested_entries = [since[0] for since, _ in nested]

    def nested_in(since, to):
        first, last = bisect.bisect_right(nested_entries, since[0]), bisect.bisect_left(nested_entries, to[0])
        return sum(1 for _, high in nested[first:last] if high[0] < to[0])

    unnested = sum(1 for since, to in timers if not since[1] and not to[1] and nested_in(since, to) != 1)
    if unnested:
        errors.append(f"{unnested} timer periods without exactly one nested interrupt")
    entries = [since[0] for since, _ in timers if not since[1]]
    # Within a stretch of the coverage, an interval between two entries is one period.
    stretch = [next(n for n, (low, high) in enumerate(covered) if low <= entry <= high) for entry in entries]
    intervals = [b - a for (a, s), (b, t) in zip(zip(entries, stretch), zip(entries[1:], stretch[1:])) if s == t]
    strays = sum(1 for interval in intervals if round(interval / PERIOD_CYCLES) != 1)
    if strays:
        errors.append(f"{strays} intervals between timer entries are not one period")
    if len(intervals) < 2:
        return errors + [f"{len(entries)} timer entries on SWO"]
    print(f"SWO: {len(entries)} timer entries, {len(nested)} nested; intervals of {min(intervals)} to "
          f"{max(intervals)} cycles, {sum(intervals) / len(intervals):.4f} on average")
    if abs(sum(intervals) / len(intervals) - PERIOD_CYCLES) > 0.1:
        errors.append(f"the timer's intervals average {sum(intervals) / len(intervals):.4f} cycles, "
                      f"not {PERIOD_CYCLES}")
    # The sampler is woken by the timer, through the condition variable: a
    # wake within a span of the timer SWO dates is caused by it.
    cycles = {int(words[1].split("-")[0]): int(words[2]) for words in (line.split() for line in decoded.splitlines())
              if words[:1] == ["event"]}
    timer_spans = sorted((since[0], to[0]) for number, since, to, delayed, *_ in lines
                         if number == TIMER_EXCEPTION and not delayed)
    timer_entries = [low for low, _ in timer_spans]
    causes, outside = {}, {}
    for line in meaning.splitlines():
        wake = WAKE.fullmatch(line)
        if wake and wake["task"] == SAMPLER and wake["reason"] == "notified" and wake["at"] != "lost":
            at = cycles[int(wake["at"])]
            holding = bisect.bisect_right(timer_entries, at)
            if holding and at < timer_spans[holding - 1][1]:
                causes[wake["cause"]] = causes.get(wake["cause"], 0) + 1
            elif any(low < at < high for low, high in covered):
                outside[wake["cause"]] = outside.get(wake["cause"], 0) + 1
    timer = causes.get(f"handler:{timer_name}", 0)
    # Outside the timer's spans that no delayed timestamp dates, the wakes
    # caused by it are those of its spans that one does.
    others = sum(count for cause, count in (*causes.items(), *outside.items()) if cause != f"handler:{timer_name}")
    print(f"the sampler's wakes within a span of the timer on SWO, by cause: {causes}; "
          f"within the coverage, outside the timer: {outside}; {uncertain} uncertain by a delayed timestamp")
    if timer == 0 or others > uncertain:
        errors.append(f"the sampler's wakes within the coverage not the timer's: {others}, more than the "
                      f"{uncertain} a delayed timestamp leaves uncertain; within its spans {causes}, outside {outside}")
    return errors


def check_setpoints(host: str, capture: str, output: str) -> list[str]:
    """The half sine's excursion, decoded and bounded by kymo check."""
    positions = [int(dict(fields)["position"]) for _, name, fields in parse(output) if name == SETPOINT]
    if not positions:
        return ["no setpoint recorded"]
    low, high = min(positions), max(positions)
    print(f"{len(positions)} setpoints, from {low} to {high}")
    errors = [] if (low, high) == (0, PEAK) else [f"the setpoints run from {low} to {high}, not 0 to {PEAK}"]

    def rule(stat: str, **bounds) -> dict:
        return {"subject": SETPOINT, "metric": "value", "detail": "position", "stat": stat, **bounds}

    for rules, code, label in (([rule("min", min=low), rule("max", max=high),
                                 rule("count", min=len(positions), max=len(positions))], 0, "at the excursion"),
                               ([rule("min", min=low + 1)], 3, "min one above"),
                               ([rule("max", max=high - 1)], 3, "max one below")):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "rules.json")
            with open(path, "w", encoding="utf-8") as file:
                json.dump({"rules": rules}, file)
            done = subprocess.run([host, "check", capture, path], capture_output=True, text=True, encoding="utf-8")
        if done.returncode != code:
            errors.append(f"check {label}: exit {done.returncode}, not {code}\n{done.stdout}{done.stderr}")
    return errors


def read_words(probe_rs: str, probe: str, address: int, count: int) -> list[int]:
    """count words from the running board, through the debug port."""
    done = subprocess.run([probe_rs, "read", "--chip", CHIP, "--probe", probe, "b32", hex(address), str(count)],
                          capture_output=True, text=True, encoding="utf-8", check=True)
    return [int(word, 16) for line in done.stdout.splitlines() if ":" in line for word in line.split(":")[1].split()]


def die_name(die) -> str:
    """The DWARF name of a DIE, empty if it has none."""
    attribute = die.attributes.get("DW_AT_name")
    if attribute is None:
        return ""
    return attribute.value.decode() if isinstance(attribute.value, bytes) else str(attribute.value)


def member_offset(die) -> int:
    """The offset of a DWARF data member."""
    location = die.attributes.get("DW_AT_data_member_location")
    if location is None:
        raise ValueError(f"{die_name(die)} has no offset")
    return location.value


def ring_anchor_offset(image: str) -> int:
    """The offset of the anchor in the ring: anchor<&ring>() puts it on slot
    0's timestamp word, which is the ring's `slots` member, then the slot's
    `words` member — read from the image's DWARF, so the check follows the
    ring's layout as built. The sizes and the slot count are read with them,
    and must fit the ring's size, a misread then fails here and nowhere else."""
    with open(image, "rb") as file:
        dwarf = ELFFile(file).get_dwarf_info()
        for unit in dwarf.iter_CUs():
            ring = slot = None
            for die in unit.iter_DIEs():
                name = die_name(die)
                if die.tag == "DW_TAG_class_type" and name.startswith("ring<"):
                    ring = die
                elif die.tag == "DW_TAG_structure_type" and name == "slot":
                    slot = die
            if ring is None or slot is None:
                continue
            members = {die_name(child): member_offset(child) for child in ring.iter_children()
                       if child.tag == "DW_TAG_member"}
            words = next(member_offset(child) for child in slot.iter_children()
                         if child.tag == "DW_TAG_member" and die_name(child) == "words")
            size = ring.attributes.get("DW_AT_byte_size")
            slot_size = slot.attributes.get("DW_AT_byte_size")
            count = next((child.attributes.get("DW_AT_const_value").value
                          for child in ring.iter_children()
                          if child.tag == "DW_TAG_template_value_param" and die_name(child) == "Slots"), None)
            if size is None or slot_size is None or count is None:
                raise ValueError("the ring's DWARF lacks a size, the slot's size, or the slot count")
            if members["slots"] + count * slot_size.value != size.value:
                raise ValueError(f"the ring's DWARF does not fit: {members['slots']} + {count.value} * "
                                 f"{slot_size.value} != {size.value}")
            return members["slots"] + words
    raise ValueError(f"no kymo::ring in {image}")


def check_dwt(probe_rs: str, probe: str, nm: str, image: str) -> list[str]:
    """What the kymo::dwt session configured, read from the registers."""
    symbols = {}
    for line in subprocess.run([nm, "-C", image], capture_output=True, text=True, encoding="utf-8",
                               check=True).stdout.splitlines():
        address, _, name = line.split(" ", 2)
        symbols[name] = int(address, 16)
    try:
        anchor = symbols["trace_ring"] + ring_anchor_offset(image)
    except (KeyError, OSError, ValueError) as error:
        return [f"the anchor's address could not be read from the image: {error}"]
    position = symbols["app::(anonymous namespace)::g_position"]
    if read_words(probe_rs, probe, symbols["app::(anonymous namespace)::g_dwt_started"], 1) != [1]:
        return ["the board's kymo::dwt session: start() gave none, or anchor() or watch() found no comparator"]
    words = read_words(probe_rs, probe, 0xE0001020, 16)
    comparators = [(words[4 * n], words[4 * n + 2]) for n in range(4)]
    # A data value on write (MATCH 0b1101, ACTION 0b10) of 4 bytes (DATAVSIZE 2).
    sent = {comp: n for n, (comp, function) in enumerate(comparators) if function & 0xC3F == 0x82D}
    errors = [f"no comparator sends writes to {name} at {address:#x}"
              for name, address in (("the anchor", anchor), ("g_position", position)) if address not in sent]
    watchpoint = comparators[WATCHPOINT_COMPARATOR]
    if (watchpoint[0], watchpoint[1] & 0xFFF) != (WATCHPOINT_ADDRESS, WATCHPOINT_FUNCTION):
        errors.append(f"the debugger's watchpoint is gone: {watchpoint[0]:#x}, {watchpoint[1]:#x}")
    if not errors:
        # start() freed what the run before the reset left, and kept the
        # watchpoint: the anchor took, of the others, the one with the fewest
        # capabilities, the highest of those.
        ones = [bin(function >> 27).count("1") for _, function in comparators]
        free = [n for n in range(4) if n != WATCHPOINT_COMPARATOR]
        least = max(n for n in free if ones[n] == min(ones[m] for m in free))
        print(f"DWT: anchor on comparator {sent[anchor]}, g_position on {sent[position]}; capabilities {ones}")
        if sent[anchor] != least:
            errors.append(f"the anchor is on comparator {sent[anchor]}, not {least}, the least capable")
    itm_tcr = read_words(probe_rs, probe, 0xE0000E80, 1)[0]
    acpr, = read_words(probe_rs, probe, 0xE0040010, 1)
    sppr, = read_words(probe_rs, probe, 0xE00400F0, 1)
    ffcr, = read_words(probe_rs, probe, 0xE0040304, 1)
    # ITMENA, TSENA, TXENA; 8 MHz / 8 MBd; NRZ; the formatter off.
    if (itm_tcr & 0xB, acpr, sppr, ffcr) != (0xB, 0, 2, 0x100):
        errors.append(f"ITM_TCR {itm_tcr:#x}, ACPR {acpr}, SPPR {sppr}, FFCR {ffcr:#x}: not SWO at 8 MBd")
    dwt_ctrl, = read_words(probe_rs, probe, 0xE0001000, 1)
    if dwt_ctrl & (1 << 16) == 0:
        errors.append(f"DWT_CTRL {dwt_ctrl:#x}: the board's kymo::dwt session: exceptions() left EXCTRCENA clear")
    # CYCEVTENA, CYCTAP on bit 10, POSTPRESET 15: a tick every 1024 x 16 cycles.
    if dwt_ctrl & TICK_FIELDS != TICK_FIELDS:
        errors.append(f"DWT_CTRL {dwt_ctrl:#x}: the board's kymo::dwt session: ticks() did not set a tick "
                      f"every 16384 cycles")
    return errors


def slope(x: list[int], y: list[float]) -> float:
    """The least-squares slope of y against x."""
    mean_x, mean_y = sum(x) / len(x), sum(y) / len(y)
    return (sum((a - mean_x) * (b - mean_y) for a, b in zip(x, y))
            / sum((a - mean_x) ** 2 for a in x))


def flash(probe_rs: str, probe: str, image: str) -> bool:
    """Flashes image, writes the debugger's watchpoint, clears DWT_CTRL and
    resets: the state check_dwt reads after. False, a probe-rs command failed."""
    for command in ("download", "write", "clear", "reset"):
        if command == "clear":
            # DWT_CTRL keeps EXCTRCENA and the tick across the reset: cleared,
            # so that only the image's exceptions() and ticks() set them.
            dwt_ctrl, = read_words(probe_rs, probe, 0xE0001000, 1)
            cleared = dwt_ctrl & ~((1 << 16) | TICK_FIELDS | (0xF << 5))
            arguments = ["write", "--probe", probe, "--chip", CHIP, "b32", "0xE0001000", hex(cleared)]
        else:
            arguments = [command, "--probe", probe, "--chip", CHIP] + {
                "download": [image], "write": WATCHPOINT, "reset": []}[command]
        flashed = subprocess.run([probe_rs] + arguments, capture_output=True, text=True, encoding="utf-8")
        if flashed.returncode != 0:
            print(flashed.stderr)
            print(f"probe-rs {command} failed")
            return False
    return True


def main() -> int:
    # The host's report holds ≤ and µ, which a Windows console's code page,
    # where only a board runs this, cannot write.
    sys.stdout.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser()
    parser.add_argument("--image", required=True)
    parser.add_argument("--host", required=True)
    parser.add_argument("--probe-rs", required=True)
    parser.add_argument("--probe-id", required=True)
    parser.add_argument("--nm", required=True)
    parser.add_argument("--seconds", type=int, default=30)
    parser.add_argument("--interrupts-on-swo", action="store_true",
                        help="the image disables the interrupts family: SWO alone traces the handlers")
    args = parser.parse_args()

    probe = f"0483:374e:{args.probe_id}"
    if not flash(args.probe_rs, probe, args.image):
        return 1
    dwt_errors = check_dwt(args.probe_rs, probe, args.nm, args.image)
    with tempfile.TemporaryDirectory() as directory:
        capture = os.path.join(directory, "board.kcap")
        record = subprocess.run(
            [args.host, "record", "--probe", "probe-rs", "--probe-id", probe, "--chip", CHIP,
             "--elf", args.image, "--duration", str(args.seconds), "--out", capture],
            stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding="utf-8")
        print(record.stderr.strip())
        if record.returncode != 0:
            print("kymo record failed")
            return 1
        decode = subprocess.run([args.host, "decode", capture], capture_output=True, text=True, encoding="utf-8")
        if decode.returncode != 0:
            print(decode.stderr)
            print("kymo decode failed")
            return 1
        if args.interrupts_on_swo:
            meaning = subprocess.run([args.host, "decode", capture, "--meaning"], capture_output=True, text=True,
                                     encoding="utf-8")
            if meaning.returncode != 0:
                print(meaning.stderr)
                print("kymo decode --meaning failed")
                return 1
            timer_name = interrupt_name(TIMER_EXCEPTION, interrupt_names(args.host, args.image))
            left = re.search(r"leaves uncertain: (\d+)", meaning.stderr)
            board = (check(decode.stdout, DEFAULT_FAMILIES - {"interrupts"})
                     + check_board_swo(decode.stdout, meaning.stdout, int(left[1]) if left else 0, timer_name))
        else:
            board = check(decode.stdout) + check_board(decode.stdout)
        errors = (dwt_errors + board
                  + check_setpoints(args.host, capture, decode.stdout)
                  + check_stats(args.host, args.image, capture, {SAMPLING: None})
                  + check_rules(args.host, args.image, capture))
        lost = re.search(r"(\d+) slots lost", record.stderr)
        if lost is None or int(lost.group(1)) != 0:
            errors.append(f"slots lost while recording: {lost.group(1) if lost else 'no summary'}")
    for error in errors[:20]:
        print(error)
    print("RESULT:", "FAIL" if errors else "PASS")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
