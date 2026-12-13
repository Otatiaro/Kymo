/**
 * @file    dwt.cpp
 * @brief   The comparators a kymo::dwt session takes: the least capable free
 *          one that sends data values for the anchor, the next ones for the
 *          variables, the same whatever the order of anchor() and watch(),
 *          checked at compile time against the registers of real chips; and,
 *          under QEMU, which models no DWT comparator, every call before
 *          start() refused, start() giving its session once, anchor() and
 *          both forms of watch() refusing, the address a member's comparator
 *          watches, and what start(), exceptions(), ticks() and retune()
 *          publish.
 *
 * The data trace itself runs on hardware only: the NUCLEO-H563ZI's board
 * test (target/opsy/tests/board).
 */
#include "../qemu/qemu.hpp"
#include "../qemu/register_inspector.hpp"

#include <kymo/dwt.hpp>
#include <kymo/registers.hpp>
#include <kymo/ring.hpp>
#include <session_inspector.hpp>

#include <array>
#include <cstddef>
#include <cstdint>
#include <optional>

namespace
{

using kymo::dwt::detail::armv8m;

/** @brief DWT_CTRL with @p comparators comparators, trace packets supported. */
constexpr std::uint32_t ctrl_with(std::size_t comparators)
{
	return static_cast<std::uint32_t>(comparators) << 28;
}

constexpr std::uint32_t notrcpkt = 1U << 27;

using kymo::dwt::detail::role;

/** @brief The comparator anchor() (@p what role::anchor) or watch() takes among @p functions. */
template<std::size_t N>
constexpr std::optional<std::uint32_t> take(role what, std::uint32_t ctrl, std::array<std::uint32_t, N> const& functions)
{
	return kymo::dwt::detail::choose(what, ctrl, [&](std::uint32_t n) { return functions.at(n); });
}

/** @brief The comparator anchor() takes among @p functions: the least capable free one. */
template<std::size_t N>
constexpr std::optional<std::uint32_t> choose(std::uint32_t ctrl, std::array<std::uint32_t, N> const& functions)
{
	return take(role::anchor, ctrl, functions);
}

constexpr std::uint32_t in_use = 0x82D; ///< a data value on write, 4 bytes
/// What set_comparator() writes to DWT_FUNCTIONn, 4 bytes: the session's comparator.
constexpr std::uint32_t session_set = armv8m ? in_use : 0b1101U;

// Each table is checked on the architecture it reads as: `!armv8m ||` or
// `armv8m ||` before each check.

// The STM32H563's four comparators, DWT_FUNCTIONn.ID read on the board:
// cycle counter + instruction + data address; instruction and data address
// with limits; instruction + data address; all, data value matching included.
constexpr std::array<std::uint32_t, 4> h563{0b01011U << 27, 0b11010U << 27, 0b01010U << 27, 0b11110U << 27};
static_assert(!armv8m || choose(ctrl_with(4), h563) == 2U, "the anchor goes on the comparator with the fewest capabilities");

constexpr auto h563_anchored = [] {
	auto functions = h563;
	functions[2] |= in_use;
	return functions;
}();
static_assert(!armv8m || choose(ctrl_with(4), h563_anchored) == 1U, "a tie goes to the higher number, comparator 0 kept for the cycle counter");

constexpr auto h563_full = [] {
	auto functions = h563_anchored;
	functions[0] |= in_use;
	functions[1] |= in_use;
	functions[3] |= in_use;
	return functions;
}();
static_assert(!armv8m || choose(ctrl_with(4), h563_full) == std::nullopt, "no free comparator");

/// The H563 with comparator 0 taken by the debugger: a watchpoint.
constexpr auto h563_debugged = [] {
	auto functions = h563;
	functions[0] |= 0x01DU;
	return functions;
}();

constexpr std::array<std::uint32_t, 6> beyond_four{
	0b11110U << 27, 0b11110U << 27, 0b11110U << 27, 0b11110U << 27, 0b01000U << 27, 0b01000U << 27,
};
static_assert(!armv8m || choose(ctrl_with(6), beyond_four) == 3U, "only the first four comparators send data values");

constexpr std::array<std::uint32_t, 2> without_value{0b00000U << 27, 0b11110U << 27};
static_assert(!armv8m || choose(ctrl_with(2), without_value) == 1U, "a comparator without Data Address With Value is left");
static_assert(!armv8m || choose(ctrl_with(4) | notrcpkt, h563) == std::nullopt, "NOTRCPKT: no trace packets");

// ARMv7-M does not tell a comparator's capabilities: the last free one.
constexpr std::array<std::uint32_t, 4> cortex_m4{0, 0, 0, 0};
static_assert(armv8m || choose(ctrl_with(4), cortex_m4) == 3U, "the anchor goes on the last comparator");

constexpr std::array<std::uint32_t, 4> m4_anchored{0, 0, 0, in_use & 0xFU};
static_assert(armv8m || choose(ctrl_with(4), m4_anchored) == 2U, "the next variable on the last free comparator");
static_assert(armv8m || choose(ctrl_with(4) | notrcpkt, cortex_m4) == std::nullopt, "NOTRCPKT: no trace packets");

/// The M4 with comparator 1 taken by the debugger: a watchpoint.
constexpr std::array<std::uint32_t, 4> m4_debugged{0, 0b0101, 0, 0};

/// The Cortex-M7's four comparators: ARMv7-M's, which do not tell their capabilities either.
constexpr std::array<std::uint32_t, 4> cortex_m7{0, 0, 0, 0};

static_assert(choose(ctrl_with(0), std::array<std::uint32_t, 0>{}) == std::nullopt, "no comparator");

/// No comparator, in place() and base().
constexpr std::uint32_t none = 0xFFFFFFFF;

/**
 * @brief The comparator each of @p calls calls takes, in call order, on a DWT
 *        whose comparators start as @p functions: anchor() at rank
 *        @p anchor_at, watch() at the others; none where a call finds none.
 *        Each call sets its comparator as set_comparator() does.
 */
template<std::size_t N>
constexpr std::array<std::uint32_t, N> place(std::array<std::uint32_t, N> functions, std::size_t calls, std::size_t anchor_at)
{
	std::array<std::uint32_t, N> taken{};
	for (std::size_t call = 0; call < calls; ++call)
	{
		std::optional<std::uint32_t> const n = take(call == anchor_at ? role::anchor : role::variable, ctrl_with(N), functions);
		if (n)
			functions.at(*n) |= session_set;
		taken.at(call) = n ? *n : none;
	}
	return taken;
}

/**
 * @brief The comparators the anchor and then N - 1 variables took before the
 *        order had no effect (470c4fc, the base): each call the least capable
 *        free one, anchor() called first; none where a call finds none.
 */
template<std::size_t N>
constexpr std::array<std::uint32_t, N> base(std::array<std::uint32_t, N> functions)
{
	std::array<std::uint32_t, N> taken{};
	for (std::size_t call = 0; call < N; ++call)
	{
		std::optional<std::uint32_t> const n = choose(ctrl_with(N), functions);
		if (n)
			functions.at(*n) |= session_set;
		taken.at(call) = n ? *n : none;
	}
	return taken;
}

/**
 * @brief Whether the order of anchor() and watch() has no effect on a DWT
 *        whose comparators start as @p functions (A14): for every number of
 *        calls the free comparators hold and every rank of the anchor among
 *        them, the anchor takes the base's anchor comparator, and the k-th
 *        variable called the base's k-th variable comparator (base()).
 */
template<std::size_t N>
constexpr bool order_has_no_effect(std::array<std::uint32_t, N> const& functions)
{
	std::array<std::uint32_t, N> const expected = base(functions);
	if (expected.at(0) == none)
		return false;
	std::size_t free = 0;
	while (free < N && expected.at(free) != none)
		++free;
	for (std::size_t calls = 1; calls <= free; ++calls)
		for (std::size_t anchor_at = 0; anchor_at < calls; ++anchor_at)
		{
			std::array<std::uint32_t, N> const taken = place(functions, calls, anchor_at);
			std::size_t variable = 1;
			for (std::size_t call = 0; call < calls; ++call)
				if (taken.at(call) != (call == anchor_at ? expected.at(0) : expected.at(variable++)))
					return false;
		}
	return true;
}

/** @brief @p left == @p right: std::array's == is constexpr from C++20 only. */
template<std::size_t N>
constexpr bool same(std::array<std::uint32_t, N> const& left, std::array<std::uint32_t, N> const& right)
{
	for (std::size_t i = 0; i < N; ++i)
		if (left.at(i) != right.at(i))
			return false;
	return true;
}

static_assert(!armv8m || same(base(h563), {2, 1, 0, 3}),
              "the H563 at the base: the anchor on comparator 2, the variables on 1, 0, then 3");
static_assert(!armv8m || order_has_no_effect(h563), "the H563: those comparators whatever the order");
static_assert(!armv8m || order_has_no_effect(h563_debugged), "the H563, one comparator the debugger's: likewise");
static_assert(armv8m || same(base(cortex_m4), {3, 2, 1, 0}),
              "the M4 at the base: the anchor on the last comparator, the variables down from it");
static_assert(armv8m || order_has_no_effect(cortex_m4), "the M4: those comparators whatever the order");
static_assert(armv8m || order_has_no_effect(m4_debugged), "the M4, one comparator the debugger's: likewise");
static_assert(armv8m || order_has_no_effect(cortex_m7), "the M7: likewise");

// What start() frees after a reset: what sends trace packets, not a debugger's
// watchpoint or trigger.
using kymo::dwt::detail::sends_trace;
static_assert(!sends_trace(0), "a disabled comparator");
static_assert(!armv8m || sends_trace(0x82D), "a data value on write");
static_assert(!armv8m || sends_trace(0x03D), "a data address on write");
static_assert(!armv8m || !sends_trace(0x01D), "a watchpoint: a debug event");
static_assert(!armv8m || !sends_trace(0x00D), "a trigger for another comparator");
static_assert(!armv8m || !sends_trace(0x020), "a trace action with matching disabled");
static_assert(armv8m || (sends_trace(0b1101) && sends_trace(0b1111) && sends_trace(0b1100)), "data values");
static_assert(armv8m || (sends_trace(0b0001) && sends_trace(0b0010) && sends_trace(0b0011)), "the PC and data values");
static_assert(armv8m || (!sends_trace(0b0101) && !sends_trace(0b0110) && !sends_trace(0b0111)), "watchpoints");
static_assert(armv8m || (!sends_trace(0b0100) && !sends_trace(0b1000) && !sends_trace(0b1011)), "PC watchpoint and CMPMATCH");

// DWT_CTRL for a tick: CYCEVTENA (bit 22), CYCTAP (bit 9), POSTINIT (8:5) and
// POSTPRESET (4:1) both the count less one.
using kymo::dwt::detail::tick_fields;
static_assert(tick_fields(64) == 0x400000, "64: bit 6, every count");
static_assert(tick_fields(1024) == 0x4001FE, "1024: bit 6, sixteen counts, the finer tap first");
static_assert(tick_fields(2048) == 0x400222, "2048: bit 10, two counts");
static_assert(tick_fields(16384) == 0x4003FE, "16384: bit 10, sixteen counts");
static_assert(tick_fields(0) == 0 && tick_fields(32) == 0 && tick_fields(1088) == 0 && tick_fields(17408) == 0,
              "no tap and count give 0, 32, 17 x 64 or 17 x 1024");

// What start() turns off in DWT_CTRL after a reset: SYNCTAP (11:10),
// PCSAMPLENA (12) and EXCTRCENA to CYCEVTENA (16 to 22), not the tick's
// counter fields.
using kymo::dwt::detail::dwt_packet_fields;
static_assert(dwt_packet_fields == 0x7F1C00, "SYNCTAP, PCSAMPLENA and bits 16 to 22");
static_assert((dwt_packet_fields & tick_fields(16384)) == kymo::dwt::detail::dwt_cycevtena, "of a tick, CYCEVTENA alone");

// TPIU_ACPR: the trace clock's divisor less one.
using kymo::dwt::detail::tpiu_prescaler;
static_assert(tpiu_prescaler<8'000'000, 2'000'000>() == 3, "8 MHz / 2 MBd: a divisor of 4");
static_assert(tpiu_prescaler<8'000'000, 8'000'000>() == 0, "the trace clock itself: a divisor of 1");
static_assert(tpiu_prescaler<81'920'000, 10'000>() == 8191, "a divisor of 8192, the most");

kymo::ring<16> dwt_ring;
std::uint32_t watched;

struct base_part
{
	std::uint8_t flags;
	std::uint8_t mode;
};

struct motor : base_part
{
	std::uint16_t current;
	std::uint32_t steps;
};

motor watched_motor;

[[noreturn]] void fail(char const* what)
{
	qemu::write("FAIL: ");
	qemu::write(what);
	qemu::write("\n");
	qemu::finish(false);
}

using inspect = kymo::dwt::detail::session_inspector;

/// The session start<8'000'000, 2'000'000>() gives.
using session = kymo::dwt::session<2'000'000>;

} // namespace

/// What each function costs, out of line for cost measures: their sizes in the image.
[[gnu::noinline]] std::optional<session> dwt_start()
{
	return kymo::dwt::start<8'000'000, 2'000'000>();
}

[[gnu::noinline]] bool dwt_anchor(session const& swo)
{
	return swo.anchor<&dwt_ring>();
}

[[gnu::noinline]] bool dwt_watch(session const& swo)
{
	return swo.watch<&watched>();
}

[[gnu::noinline]] bool dwt_watch_member(session const& swo)
{
	return swo.watch<&watched_motor, &motor::steps>();
}

[[gnu::noinline]] bool dwt_exceptions(session const& swo)
{
	return swo.exceptions();
}

[[gnu::noinline]] bool dwt_ticks(session const& swo)
{
	return swo.ticks();
}

[[gnu::noinline]] bool dwt_retune(session const& swo)
{
	return swo.retune<16'000'000>();
}

void test_main()
{
	// The address a member's comparator watches: the member's, not the
	// object's, a base class's member included.
	using kymo::dwt::detail::member_address;
	// NOLINTBEGIN(cppcoreguidelines-pro-type-reinterpret-cast): the addresses compared
	if (member_address<&watched_motor, &motor::steps>() != reinterpret_cast<std::uintptr_t>(&watched_motor.steps) ||
	    member_address<&watched_motor, &motor::steps>() == reinterpret_cast<std::uintptr_t>(&watched_motor) ||
	    member_address<&watched_motor, &motor::mode>() != reinterpret_cast<std::uintptr_t>(&watched_motor.mode))
		fail("a member's comparator does not watch the member");
	// NOLINTEND(cppcoreguidelines-pro-type-reinterpret-cast)
	if (inspect::swo_baud() != 0 || inspect::ctrl_set() != 0)
		fail("a baud rate or DWT_CTRL published before start()");
	// A call before start(), through a session start() did not give (as `->`
	// on an empty one): false, the DWT untouched.
	using registers = kymo::detail::register_inspector;
	std::uint32_t const ctrl_before = registers::word_at(kymo::detail::dwt_ctrl);
	std::uint32_t const tcr_before = registers::word_at(kymo::detail::itm_tcr);
	std::uint32_t const acpr_before = registers::word_at(kymo::detail::tpiu_acpr);
	session const unstarted = inspect::unstarted<2'000'000>();
	if (dwt_anchor(unstarted) || dwt_watch(unstarted) || dwt_watch_member(unstarted) || dwt_exceptions(unstarted) ||
	    dwt_ticks(unstarted) || dwt_retune(unstarted))
		fail("a call before start() did not return false");
	if (registers::word_at(kymo::detail::dwt_ctrl) != ctrl_before || inspect::ctrl_set() != 0 || inspect::swo_baud() != 0)
		fail("a call before start() wrote DWT_CTRL or a baud rate");
	if (registers::word_at(kymo::detail::itm_tcr) != tcr_before || registers::word_at(kymo::detail::tpiu_acpr) != acpr_before)
		fail("a call before start() wrote ITM_TCR or TPIU_ACPR");
	auto const swo = dwt_start();
	if (!swo)
		fail("start() gave no session");
	if (inspect::swo_baud() != 2'000'000)
		fail("start() did not publish its baud rate");
	if (kymo::dwt::start<8'000'000, 4'000'000>())
		fail("a second start() gave a session");
	if (inspect::swo_baud() != 2'000'000)
		fail("a second start() changed the baud rate");
	if (dwt_anchor(*swo))
		fail("anchor() took a comparator QEMU does not model");
	if (dwt_watch(*swo))
		fail("watch() took a comparator QEMU does not model");
	if (dwt_watch_member(*swo))
		fail("watch() of a member took a comparator QEMU does not model");
	// What each call sets, published whatever QEMU's DWT_CTRL reads back.
	if (!dwt_exceptions(*swo) || (inspect::ctrl_set() & 0x10000U) == 0)
		fail("ctrl_set misses the exceptions' trace");
	if (!dwt_ticks(*swo) || (inspect::ctrl_set() & 0x4003FEU) != 0x4003FEU)
		fail("ctrl_set misses the tick");
	std::uint32_t const ctrl = inspect::ctrl_set();
	if (!dwt_retune(*swo))
		fail("retune() after start() returned false");
	if (inspect::swo_baud() != 2'000'000)
		fail("retune() changed the baud rate start() set");
	if (inspect::ctrl_set() != ctrl)
		fail("retune() changed DWT_CTRL");
	qemu::finish(true);
}
