"""The oracle's handling of the SWO on packets no clean capture holds: a
handler left open at the end of a stretch, an exit of one entered before the
stretch, an exit that is not the innermost one, a return to thread mode with
handlers open, a packet dated by a delayed timestamp, an event whose cycles
step back, an adapter's span outside the SWO's span that would give its
costs; and the causes the SWO gives the wakes."""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import oracle  # noqa: E402


class Nest(unittest.TestCase):
    def test_a_handler_open_at_the_end_of_a_stretch_ends_there_lost(self):
        lines, contradictions = oracle.nest([(0, 100)], [(10, 61, "entered")])
        self.assertEqual(lines, [(61, (10, False), (100, True), False, 10, 100)])
        self.assertEqual(contradictions, [])

    def test_an_exit_of_a_handler_entered_before_the_stretch_starts_it_lost(self):
        lines, contradictions = oracle.nest([(0, 100)], [(10, 61, "exited")])
        self.assertEqual(lines, [(61, (0, True), (10, False), False, 0, 10)])
        self.assertEqual(contradictions, [])

    def test_an_exit_that_is_not_the_innermost_contradicts(self):
        packets = [(10, 15, "entered"), (20, 61, "entered"), (30, 15, "exited")]
        lines, contradictions = oracle.nest([(0, 100)], packets)
        self.assertEqual(contradictions, [30])
        self.assertNotIn((61, (20, False), (30, False), False, 20, 30), lines)

    def test_a_span_with_a_bound_a_delayed_timestamp_dates_is_delayed(self):
        # TIM2's entry came after the timestamp at 5; IRQ46's exit after the one at 35.
        packets = [(10, 61, "entered", 5), (20, 61, "exited", None), (30, 62, "entered", None),
                   (40, 62, "exited", 35)]
        lines, _ = oracle.nest([(0, 100)], packets)
        self.assertEqual([line[3:] for line in lines], [(True, 5, 20), (True, 30, 35)])

    def test_the_decoded_lines_say_which_packets_are_delayed(self):
        _, _, packets = oracle.swo("swo 0 100\nexception 10 61 entered\nexception 20 61 exited delayed 12\n"
                                   "exception 30 62 entered shared 20\n")
        self.assertEqual(packets, [(10, 61, "entered", None), (20, 61, "exited", 12), (30, 62, "entered", 20)])


class TakeSwo(unittest.TestCase):
    @staticmethod
    def found(interrupts):
        return {"interrupts": interrupts, "contradictions": [], "traced": {61: ("IRQ45 (isr)", "isr")}}

    ITEMS = [{"kind": "event", "cycles": 5}, {"kind": "event", "cycles": 15}, {"kind": "event", "cycles": 35}]

    def test_a_return_to_thread_mode_with_a_handler_open_contradicts_at_its_element(self):
        found = self.found([])
        decoded = "swo 0 100\nexception 10 61 entered\nexception 20 0 returned\n"
        oracle.take_swo(found, self.ITEMS, decoded, {}, {})
        self.assertEqual(found["contradictions"], [1])

    def test_an_edge_follows_the_latest_cycles_of_the_events(self):
        # Event 2 steps back to 15 from 30: the contradiction at 20 is after event 0.
        items = [{"kind": "event", "cycles": cycles} for cycles in (5, 30, 15, 35)]
        found = self.found([])
        decoded = "swo 0 100\nexception 10 61 entered\nexception 20 0 returned\n"
        oracle.take_swo(found, items, decoded, {}, {})
        self.assertEqual(found["contradictions"], [0])

    def test_an_adapter_span_the_swo_span_does_not_hold_gives_no_cost(self):
        found = self.found([("IRQ45 (isr)", 0, (2, 25, False), (2, 30, False), False, "isr")])
        decoded = "swo 0 100\nexception 10 61 entered\nexception 20 61 exited\n"
        oracle.take_swo(found, self.ITEMS, decoded, {}, {})
        self.assertEqual(found["costs"], [])

    def test_an_adapter_span_the_swo_span_holds_gives_its_costs(self):
        found = self.found([("IRQ45 (isr)", 0, (2, 25, False), (2, 30, False), False, "isr")])
        decoded = "swo 0 100\nexception 20 61 entered\nexception 40 61 exited\n"
        oracle.take_swo(found, self.ITEMS, decoded, {}, {})
        self.assertEqual(found["costs"], [("IRQ45 (isr)", (1, 20, False), (2, 25, False), (2, 30, False),
                                           (2, 40, False))])

    ACTIVATION = ("task", "notified", "task:main")

    def causes(self, activations, sites, decoded):
        found = self.found([])
        found["activations"] = [self.ACTIVATION[:2] + (cause,) + edges for cause, edges in activations]
        found["sites"] = sites
        oracle.take_swo(found, self.ITEMS, decoded, {}, {})
        return [cause for _, _, cause, *_ in found["activations"]]

    WAKE_15 = ((1, 15, False), (2, 35, False), False)
    WAKE_35 = ((2, 35, False), (2, 35, False), True)

    def test_a_wake_in_a_handler_only_the_swo_traces_is_its(self):
        # Wakes at 15, in IRQ46 (62); at 35, in SVCall (11), the kernel's.
        decoded = "swo 0 100\nexception 10 62 entered\nexception 20 62 exited\n" \
                  "exception 30 11 entered\nexception 40 11 exited\n"
        self.assertEqual(self.causes([("task:main", self.WAKE_15), ("task:main", self.WAKE_35)],
                                     {1: (None, False), 2: (None, False)}, decoded),
                         ["handler:IRQ46", "task:main"])
        # Entered before the adapter's handler: not within it.
        self.assertEqual(self.causes([("handler:other", self.WAKE_15)], {1: ((12, "other", "other"), False)}, decoded),
                         ["handler:other"])

    def test_a_wake_where_a_handler_only_may_run_is_the_one_that_surely_runs(self):
        decoded = "swo 0 100\nexception 10 62 entered\nexception 20 62 exited\n"
        self.assertEqual(self.causes([("elapsed", self.WAKE_15)], {1: (None, True)}, decoded), ["elapsed"])
        # IRQ46's exit, dated 20, came after the timestamp at 10: it may
        # have ended before the wake at 15, and nothing surely runs there.
        delayed = "swo 0 100\nexception 10 62 entered\nexception 20 62 exited delayed 10\n"
        self.assertEqual(self.causes([("task:main", self.WAKE_15)], {1: (None, False)}, delayed), ["task:main"])
        # IRQ46's entry, dated 18 within IRQ47, may have come after the
        # timestamp at 12, before the wake at 15: IRQ47 surely runs there.
        late = "swo 0 100\nexception 5 63 entered\nexception 18 62 entered delayed 12\n" \
               "exception 25 62 exited\nexception 25 63 returned\nexception 30 63 exited\n"
        self.assertEqual(self.causes([("task:main", self.WAKE_15)], {1: (None, False)}, late), ["handler:IRQ47"])

    def test_a_handler_holds_a_wake_from_its_entry_to_before_its_exit(self):
        at_entry = "swo 0 100\nexception 15 62 entered\nexception 25 62 exited\n"
        at_exit = "swo 0 100\nexception 5 62 entered\nexception 15 62 exited\n"
        self.assertEqual(self.causes([("task:main", self.WAKE_15)], {1: (None, False)}, at_entry), ["handler:IRQ46"])
        self.assertEqual(self.causes([("task:main", self.WAKE_15)], {1: (None, False)}, at_exit), ["task:main"])

    def test_the_adapter_s_own_handler_is_no_other(self):
        # The adapter's isr, entered at 12 for IRQ45 (61); the SWO's entry of
        # the same run, dated 13, came after the timestamp at 3.
        decoded = "swo 0 100\nexception 13 61 entered delayed 3\nexception 20 61 exited\n"
        self.assertEqual(self.causes([("handler:isr (IRQ45)", self.WAKE_15)],
                                     {1: ((12, "isr (IRQ45)", "isr"), False)}, decoded),
                         ["handler:IRQ45"])

    def test_a_wake_after_a_loss_is_left_alone(self):
        decoded = "swo 0 100\nexception 10 62 entered\nexception 20 62 exited\n"
        lost = ((1, 15, True), (2, 35, False), False)
        self.assertEqual(self.causes([(None, lost)], {1: (None, False)}, decoded), [None])

    def test_a_handler_both_channels_trace_is_named_by_its_interrupt(self):
        # The adapter's isr, entered at 12 for IRQ45 (61), which the SWO
        # enters at 10: IRQ45.
        decoded = "swo 0 100\nexception 10 61 entered\nexception 20 61 exited\n"
        self.assertEqual(self.causes([("handler:isr (IRQ45)", self.WAKE_15)],
                                     {1: ((12, "isr (IRQ45)", "isr"), False)}, decoded),
                         ["handler:IRQ45"])


if __name__ == "__main__":
    unittest.main()
