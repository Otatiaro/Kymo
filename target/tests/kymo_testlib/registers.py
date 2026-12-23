"""The debug registers of a Cortex-M the tests read or write, by address (ARMv7-M, ARMv8-M)."""

DWT_CTRL = 0xE0001000
DWT_COMP0 = 0xE0001020
DWT_FUNCTION0 = 0xE0001028
DWT_STRIDE = 16  # from a comparator's registers to the next one's
COMPARATORS = 4
DEMCR = 0xE000EDFC
ITM_TCR = 0xE0000E80
TPIU_ACPR = 0xE0040010
TPIU_SPPR = 0xE00400F0
TPIU_FFCR = 0xE0040304

# DWT_CTRL's tick: an event counter packet each time POSTCNT runs out, tapped
# on bit 10 of the cycle counter with CYCTAP, bit 6 without.
CYCTAP = 1 << 9
CYCEVTENA = 1 << 22


def dwt_comp(n: int) -> int:
    """DWT_COMPn."""
    return DWT_COMP0 + DWT_STRIDE * n


def dwt_function(n: int) -> int:
    """DWT_FUNCTIONn."""
    return DWT_FUNCTION0 + DWT_STRIDE * n
