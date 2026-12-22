/**
 * @file    session_state.hpp
 * @brief   Variables watched by the DWT: each write to one is sent on SWO,
 *          its value and a local timestamp, without code where it is written;
 *          and, optionally, every exception's entry and exit, and a periodic
 *          tick.
 *
 * The program configures the chip's SWO pin and trace clock, then calls
 * start(), which configures the ITM and the TPIU (asynchronous NRZ at the
 * given baud rate) and passes the session, through which it chooses what they
 * send, to the function it is given:
 *
 *     kymo::ring<1024> os;
 *     std::uint32_t speed;   // a static variable of 1, 2 or 4 bytes
 *     struct motor { std::int16_t current; std::uint16_t steps; } axis;
 *
 *     // Trace clock and baud rate, checked at compile time: a whole divisor.
 *     bool const on = kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
 *         return swo.anchor<&os>() && swo.watch<&speed>()   // in any order
 *                && swo.watch<&axis, &motor::steps>()   // a member of a static object
 *                && swo.exceptions()   // optional: every exception
 *                && swo.ticks();       // optional: a tick every 16384 cycles
 *     });
 *
 * Nothing configures the DWT but through the session, and start() gives it
 * once: a later call touches nothing, calls nothing and returns false. The
 * session is an empty token, copied freely; dropping it stops nothing, the
 * configuration lives in the hardware. Its type carries the baud rate start()
 * set: after the trace clock changes, retune<TraceClock>(), on a copy kept,
 * sets the TPIU's divisor again for that rate, checked at compile time, and
 * leaves the comparators; the host keeps reading the line. Changing the baud
 * rate takes a restart.
 *
 * SWO needs no ring: without one, the ticks date the stream (the host's
 * `kymo record --swo-only`).
 *
 * **The anchor.** anchor() puts a comparator on the timestamp word of the
 * ring's slot 0: each event that starts at slot 0, at most once a lap, sends
 * its timestamp on SWO, a point both streams share exactly. The host dates
 * the samples between two anchors by the ITM's local timestamps, and checks
 * that their sum matches the anchors' difference. **This comparator must
 * stay as anchor() configured it while the trace runs**: a debugger
 * or a program that takes it over cuts the synchronisation, and no sample can
 * be dated any more. It is the least capable comparator able to send data
 * values, so that those which match a value or the cycle counter stay free:
 * chosen by DWT_FUNCTIONn.ID on ARMv8-M, the last one on ARMv7-M, which does
 * not tell. watch() leaves it to the anchor while another is free, and
 * a variable takes the next least capable, as with anchor() called first:
 * anchor() and watch() are called in any order, with the same comparators.
 *
 * A comparator keeps its function across a system reset, so start() first
 * frees every comparator that sends trace packets: SWO is Kymo's channel, and
 * such a comparator is a leftover of the program that ran before the reset,
 * possibly another image. A watchpoint or a trigger, which a debugger sets,
 * is in use: start() and watch() leave it.
 * The host reads every comparator at the start of a capture, through the
 * debug port, and names the addresses they watch from the ELF.
 *
 * Nothing here is in the path of an emit.
 */
#pragma once

#include <kymo/detail/ring_fwd.hpp>
// NOLINTNEXTLINE(misc-header-include-cycle): either header alone must define both the accessor and its friend.
#include <kymo/registers.hpp>

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <initializer_list>
#include <optional>
#include <type_traits>
#include <utility>

namespace kymo::dwt
{

namespace detail
{

/// ARMv8-M's DWT, which tells each comparator's capabilities; else ARMv7-M's.
#if defined(__ARM_ARCH_8M_MAIN__) || defined(__ARM_ARCH_8_1M_MAIN__)
constexpr bool armv8m = true;
#else
constexpr bool armv8m = false;
#endif
#if defined(__ARM_ARCH_7M__) || defined(__ARM_ARCH_7EM__)
constexpr bool armv7m = true;
#else
constexpr bool armv7m = false;
#endif

/**
 * @brief Does not compile on a core without the DWT's data trace, once it is
 *        called: by dwt.hpp where it is included, by start() where it is
 *        called, for kymo.hpp brings start() on every core. @p User only
 *        delays the check to that call.
 */
template<typename User, bool HasDataTrace = armv8m || armv7m>
[[nodiscard]] constexpr bool needs_data_trace()
{
	static_assert(HasDataTrace, "kymo/dwt.hpp needs ARMv7-M or ARMv8-M Mainline: the DWT data trace");
	return true;
}

// The registers, each named core::... (core::dwt_ctrl): registers.hpp's
// table, the one place their addresses are written. A register declared
// again here compiles, but the code, naming core::, does not read it.
namespace core = ::kymo::detail;

constexpr std::uint32_t itm_itmena = 1U << 0;
constexpr std::uint32_t itm_tsena = 1U << 1;
constexpr std::uint32_t itm_txena = 1U << 3;
constexpr std::uint32_t itm_busy = 1U << 23;
/// ITM_TCR as start() and retune() leave it. Its timestamp prescaler is left
/// off: it needs SWOENA, which holds the timestamps' counter in reset while
/// the line is idle, and then they no longer add up to the cycles.
constexpr std::uint32_t itm_on = itm_itmena | itm_tsena | itm_txena;

constexpr std::uint32_t tpiu_nrz = 2;
constexpr std::uint32_t tpiu_formatter_off = 0x100; ///< TrigIn kept, EnFCont cleared
/// TPIU_ACPR.PRESCALER's 13 bits, on the Cortex-M3, M4 and M7: the divisor at most.
constexpr std::uint32_t tpiu_max_divisor = 0x2000;

constexpr std::uint32_t dwt_exctrcena = 1U << 16;
constexpr std::uint32_t dwt_cycevtena = 1U << 22;
/// SYNCTAP, PCSAMPLENA, EXCTRCENA, the event counters' CPI to FOLD EVTENA and
/// CYCEVTENA: the fields of DWT_CTRL that send packets.
constexpr std::uint32_t dwt_packet_fields = (3U << 10) | (1U << 12) | (0x7FU << 16);
constexpr std::uint32_t dwt_cyctap = 1U << 9; ///< POSTCNT counts CYCCNT's bit 10, not bit 6
constexpr std::uint32_t dwt_postinit_shift = 5;
constexpr std::uint32_t dwt_postpreset_shift = 1;
constexpr std::uint32_t dwt_post_mask = 0xF;
constexpr std::uint32_t cyccnt_bit_6 = 1U << 6;   ///< POSTCNT's count, CYCTAP clear
constexpr std::uint32_t cyccnt_bit_10 = 1U << 10; ///< POSTCNT's count, CYCTAP set
constexpr std::uint32_t longest_tick = cyccnt_bit_10 * (dwt_post_mask + 1); ///< 16384 cycles
constexpr std::uint32_t dwt_tick_fields =
	dwt_cycevtena | dwt_cyctap | (dwt_post_mask << dwt_postinit_shift) | (dwt_post_mask << dwt_postpreset_shift);
constexpr std::uint32_t dwt_notrcpkt = 1U << 27;
constexpr std::uint32_t dwt_numcomp_shift = 28;

constexpr std::uint32_t match_mask = 0xF;     ///< MATCH (ARMv8-M), FUNCTION (ARMv7-M): 0 is disabled

// ARMv8-M's DWT_FUNCTIONn.
constexpr std::uint32_t id_shift = 27;
constexpr std::uint32_t id_with_value = 0b01000; ///< ID bit: Data Address With Value
constexpr std::uint32_t with_value_comparators = 4; ///< only the first four send data values
constexpr std::uint32_t match_write_with_value = 0b1101;
constexpr std::uint32_t action_shift = 4;
constexpr std::uint32_t action_mask = 0b11;
constexpr std::uint32_t action_data_value_packet = 0b10;
constexpr std::uint32_t action_data_value = action_data_value_packet << action_shift;
constexpr std::uint32_t datavsize_shift = 10;
// ARMv7-M's DWT_FUNCTIONn.
constexpr std::uint32_t function_write_value = 0b1101; ///< data value packet on write, EMITRANGE 0

/// What session_state::set_comparator() writes to DWT_FUNCTIONn, size apart,
/// and the bits that tell it: a data value on write.
constexpr std::uint32_t session_function = armv8m ? action_data_value | match_write_with_value : function_write_value;
constexpr std::uint32_t session_function_mask = armv8m ? (action_mask << action_shift) | match_mask : match_mask;

/**
 * @brief DWT_CTRL's CYCEVTENA, CYCTAP, POSTINIT and POSTPRESET for a tick
 *        every @p cycles cycles; 0 when no tap and count give it.
 */
[[nodiscard]] constexpr std::uint32_t tick_fields(std::uint32_t cycles)
{
	for (std::uint32_t const tap : {cyccnt_bit_6, cyccnt_bit_10})
		if (cycles % tap == 0 && cycles / tap >= 1 && cycles / tap <= dwt_post_mask + 1)
		{
			std::uint32_t const post = (cycles / tap) - 1;
			return dwt_cycevtena | (tap == cyccnt_bit_6 ? 0 : dwt_cyctap) | (post << dwt_postinit_shift) |
			       (post << dwt_postpreset_shift);
		}
	return 0;
}

/**
 * @brief TPIU_ACPR for a baud rate of @p Baud out of a trace clock of
 *        @p TraceClock, both in Hz: checked at compile time, a whole divisor
 *        of 1 to 8192. Each check is kept from running by the ones before, so
 *        a call fails on one message alone.
 */
template<std::uint32_t TraceClock, std::uint32_t Baud>
[[nodiscard]] constexpr std::uint32_t tpiu_prescaler()
{
	static_assert(Baud != 0, "the baud rate is not zero");
	static_assert(Baud == 0 || Baud <= TraceClock, "the baud rate is at most the trace clock: <TraceClock, Baud>");
	static_assert(Baud == 0 || Baud > TraceClock || TraceClock % Baud == 0,
	              "the TPIU divides the trace clock by a whole number: TraceClock is a multiple of Baud");
	static_assert(Baud == 0 || Baud > TraceClock || TraceClock / Baud <= tpiu_max_divisor,
	              "the TPIU divides the trace clock by 8192 at most");
	return Baud == 0 || Baud > TraceClock ? 0 : (TraceClock / Baud) - 1;
}

/** @brief The base of comparator @p n's registers, DWT_COMPn. */
[[nodiscard]] inline std::uintptr_t comparator(std::uint32_t n)
{
	return core::dwt_comp0 + (core::dwt_comparator_stride * n);
}

/// DWT_FUNCTIONn, as read: a lambda, so that choose() reads it inline, with
/// no call and no register saved around it.
constexpr auto function_register = [](std::uint32_t n) -> std::uint32_t { return core::word_at(comparator(n) + core::dwt_function_offset); };

/**
 * @brief Whether DWT_FUNCTIONn @p function sends trace packets: data values,
 *        data addresses or the PC, Kymo's channel, against a watchpoint or a
 *        trigger, which a debugger sets.
 */
[[nodiscard]] constexpr bool sends_trace(std::uint32_t function)
{
	std::uint32_t const match = function & match_mask;
	if constexpr (armv8m)
	{
		std::uint32_t const action = (function >> action_shift) & action_mask;
		return match != 0 && action >= action_data_value_packet; // 0b10 data value, 0b11 data address
	}
	else
	{
		// 0b0001 to 0b0011: the PC, a data value or both; 0b1100 to 0b1111: data
		// addresses and values. 0b0100 to 0b1011 are watchpoints and triggers.
		// NOLINTNEXTLINE(cppcoreguidelines-avoid-magic-numbers,readability-magic-numbers): ARMv7-M's FUNCTION, named above
		return (match >= 0b0001 && match <= 0b0011) || match >= 0b1100;
	}
}

/**
 * @brief The capabilities of a comparator whose DWT_FUNCTIONn.ID is @p id:
 *        the bits set among its five on ARMv8-M; 0 on ARMv7-M, which does
 *        not tell.
 *
 * Counted here: std::popcount is C++20, and __builtin_popcount calls libgcc's
 * __popcountsi2 on a Cortex-M, which has no instruction for it, in an image
 * linked without libgcc. Pairs, then fours, then all, with no loop.
 */
[[nodiscard]] constexpr std::uint32_t capabilities(std::uint32_t id)
{
	if constexpr (!armv8m)
		return 0;
	// NOLINTBEGIN(cppcoreguidelines-avoid-magic-numbers,readability-magic-numbers): the masks of a bit count
	std::uint32_t const pairs = id - ((id >> 1) & 0x55U);
	std::uint32_t const fours = (pairs & 0x33U) + ((pairs >> 2) & 0x33U);
	return (fours + (fours >> 4)) & 0x0FU;
	// NOLINTEND(cppcoreguidelines-avoid-magic-numbers,readability-magic-numbers)
}

/// What a comparator is set for: the anchor, or a variable.
enum class role : std::uint8_t
{
	anchor,
	variable,
};

/**
 * @brief The comparator anchor() (@p what role::anchor) or watch() takes,
 *        none when none is left, found in one pass: among the comparators
 *        that send data values, the least capable is the anchor's place,
 *        whether the anchor holds it already or not. The anchor takes the
 *        least capable free one; a variable the least capable free one but
 *        the place, as the anchor called first would leave it, and the place
 *        when no other is free. So the order of anchor() and watch() has no
 *        effect while they all find one.
 *
 * Least capable: fewest capabilities, then the highest number, so that those
 * which match a value or the cycle counter stay free. @p ctrl is DWT_CTRL,
 * @p function_of(n) DWT_FUNCTIONn. A comparator set as
 * session_state::set_comparator() sets one is the session's: start() freed
 * those of the program before.
 */
template<typename FunctionOf>
[[nodiscard]] constexpr std::optional<std::uint32_t> choose(role what, std::uint32_t ctrl, FunctionOf function_of)
{
	if ((ctrl & dwt_notrcpkt) != 0)
		return std::nullopt;
	std::uint32_t count = ctrl >> dwt_numcomp_shift;
	if constexpr (armv8m)
		count = count < with_value_comparators ? count : with_value_comparators;
	// Each comparator ranked by one number, lowest the least capable: its
	// capabilities, then the higher number first; its lowest bit tells a
	// taken one, and never decides, the numbers being different. Numbers, not
	// optionals assigned in the loop: that assignment is constexpr from C++20
	// only. Fewer values live in the loop: no stack for them.
	constexpr std::uint32_t taken = 1;
	constexpr std::uint32_t number_shift = 1;
	constexpr std::uint32_t last = 0xF; // DWT_CTRL.NUMCOMP's 4 bits
	constexpr std::uint32_t capability_shift = 5;
	constexpr std::uint32_t none = 0xFFFFFFFF; // taken
	std::uint32_t place = none; // the anchor's place: the least capable, free or the session's
	std::uint32_t other = none; // the least capable free one but the place
	for (std::uint32_t n = count; n-- != 0;) // down: no count kept, the rank tells the order
	{
		std::uint32_t const function = function_of(n);
		bool const free = (function & match_mask) == 0;
		if (!free && (function & session_function_mask) != session_function)
			continue; // not the session's: a debugger's watchpoint or trigger
		std::uint32_t const id = function >> id_shift; // ARMv8-M only
		if (armv8m && (id & id_with_value) == 0)
			continue;
		std::uint32_t const rank = (capabilities(id) << capability_shift) | ((last ^ n) << number_shift) |
		                           (free ? 0 : taken); // last ^ n: last - n
		if (rank < place)
		{
			if ((place & taken) == 0) // the former place, free, ahead of every other
				other = place;
			place = rank;
		}
		else if (free && rank < other)
		{
			other = rank;
		}
	}
	std::uint32_t const free_place = (place & taken) == 0 ? place : none;
	std::uint32_t rank = free_place < other ? free_place : other; // the least capable free one: the anchor's
	if (what == role::variable && other != none)
		rank = other;
	if (rank == none)
		return std::nullopt;
	return last ^ ((rank >> number_shift) & last);
}

/// The class and the type of a pointer to member, `Type Class::*`; void for
/// anything else.
template<typename>
struct member_pointer
{
	using of = void;
	using type = void;
};

template<typename Type, typename Class>
struct member_pointer<Type Class::*>
{
	using of = Class;
	using type = Type;
};

/** @brief The address of @p Object->*@p Member, the member a comparator watches. */
template<auto* Object, auto Member>
[[nodiscard]] std::uintptr_t member_address()
{
	// NOLINTNEXTLINE(cppcoreguidelines-pro-type-reinterpret-cast): the address a comparator matches
	return reinterpret_cast<std::uintptr_t>(&(Object->*Member));
}

} // namespace detail

template<std::uint32_t Baud>
class session;

namespace detail
{

// The baud rate of the session a function, or a lambda's operator(), takes.
template<std::uint32_t Baud>
std::integral_constant<std::uint32_t, Baud> baud_of(bool (*)(session<Baud>));
template<typename Lambda, std::uint32_t Baud>
std::integral_constant<std::uint32_t, Baud> baud_of(bool (Lambda::*)(session<Baud>) const);

/// The baud rate in the type of start()'s @p Configure: its value; void when
/// it is not a bool(session<Baud>).
template<typename Configure, typename = void>
struct configured
{
	using baud = void;
};

template<typename Configure>
struct configured<Configure, std::void_t<decltype(baud_of(std::declval<Configure const&>()))>>
{
	using baud = decltype(baud_of(std::declval<Configure const&>()));
};

template<typename Configure>
struct configured<Configure, std::void_t<decltype(baud_of(&Configure::operator()))>>
{
	using baud = decltype(baud_of(&Configure::operator()));
};

} // namespace detail

/**
 * @brief Starts SWO: the ITM, the TPIU (asynchronous NRZ, formatter off), and
 *        frees the comparators and turns off the fields of DWT_CTRL that send
 *        trace packets: a system reset keeps what the program before set, its
 *        tick and its exceptions' trace among them. Then passes the session
 *        to @p configure, a function or a lambda bool(session<Baud>), and
 *        returns what it returns.
 *
 * @p TraceClock is the TPIU's TRACECLKIN in Hz, Baud the line's rate in
 * bit/s: a whole divisor of 1 to 8192, checked at compile time. The program
 * configures the SWO pin and the trace clock before. Gives the session once:
 * a later call touches nothing, calls nothing and returns false.
 */
template<std::uint32_t TraceClock, typename Configure>
[[nodiscard]] bool start(Configure const& configure);

namespace detail
{

/**
 * @brief What the one session shares, whatever its baud rate: the guard that
 *        start() gives it once, what the host reads, and the writes to the
 *        hardware that start() and the session share.
 */
class session_state
{
	template<std::uint32_t Baud>
	friend class ::kymo::dwt::session;
	template<std::uint32_t TraceClock, typename Configure>
	friend bool ::kymo::dwt::start(Configure const& configure);

	[[nodiscard, gnu::always_inline]] static std::uint32_t volatile& writable(std::uintptr_t address) noexcept
	{
		return core::registers::writable(address);
	}

	/**
	 * @brief Sends each write to the @p size bytes at @p address on SWO through
	 *        the comparator choose() gives for @p what; false, nothing set, when
	 *        there is none. Out of line: anchor() and watch() share it, at every
	 *        level of optimisation.
	 */
	[[nodiscard, gnu::noinline]] static bool set_comparator(role what, std::uintptr_t address, std::size_t size)
	{
		std::optional<std::uint32_t> const n = choose(what, core::word_at(core::dwt_ctrl), function_register);
		if (!n)
			return false;
		std::uintptr_t const base = comparator(*n);
		// std::countr_zero is C++20; Kymo is C++17, on GCC or Clang. size is 1, 2 or 4.
		auto const log2_size = static_cast<std::uint32_t>(__builtin_ctz(size));
		writable(base) = static_cast<std::uint32_t>(address);
		if constexpr (armv8m)
		{
			writable(base + core::dwt_function_offset) = (log2_size << datavsize_shift) | session_function;
		}
		else
		{
			writable(base + core::dwt_mask_offset) = log2_size;
			writable(base + core::dwt_function_offset) = session_function;
		}
		return true;
	}

	/** @brief The ITM off and drained, then TPIU_ACPR set to @p prescaler. */
	static void set_prescaler(std::uint32_t prescaler)
	{
		writable(core::itm_tcr) = 0;
		while ((core::word_at(core::itm_tcr) & itm_busy) != 0)
		{
		}
		writable(core::tpiu_acpr) = prescaler;
	}

	/// start() has given its session.
	// NOLINTNEXTLINE(cppcoreguidelines-avoid-non-const-global-variables): the one session's guard
	static inline std::atomic<bool> started{false};
	/// Contract with the host (host/src/record.rs): the baud rate start() set,
	/// 0 before start().
	// NOLINTNEXTLINE(cppcoreguidelines-avoid-non-const-global-variables): written by the program, read by the host
	static inline std::atomic<std::uint32_t> swo_baud{0};
	/// Contract with the host: DWT_CTRL as start(), exceptions() and ticks()
	/// last left it, for the host to put back where a probe's connection
	/// rewrites it (a J-Link does); 0 before start().
	// NOLINTNEXTLINE(cppcoreguidelines-avoid-non-const-global-variables): written by the program, read by the host
	static inline std::atomic<std::uint32_t> ctrl_set{0};
};

} // namespace detail

/**
 * @brief What start() set up, at the baud rate @p Baud it set: the
 *        comparators, the exceptions' trace, the tick and the divisor after a
 *        change of the trace clock are configured through it alone. An empty
 *        token: copied freely, constructed by start() alone; dropping it stops
 *        nothing.
 */
template<std::uint32_t Baud>
class session
{
	using state = detail::session_state;

public:
	/**
	 * @brief Puts the anchor on the timestamp word of *@p Ring's slot 0, @p Ring
	 *        a static kymo::ring. False, nothing set, when no comparator can
	 *        send data values.
	 */
	template<auto* Ring>
	[[nodiscard]] bool anchor() const
	{
		static_assert(kymo::detail::is_ring<std::remove_cv_t<std::remove_pointer_t<decltype(Ring)>>>,
		              "anchor<&ring>() takes a kymo::ring");
		return state::set_comparator(detail::role::anchor, kymo::detail::anchor_address(*Ring), sizeof(std::uint32_t));
	}

	/**
	 * @brief Sends each write to *@p Variable on SWO, its value and a local
	 *        timestamp; false, nothing set, when no comparator is left.
	 *        @p Variable is a static variable of its own, not an element
	 *        (refused in C++17, not in C++20), of 1, 2 or 4 bytes, aligned on
	 *        its size; a member is watched by the form below.
	 */
	template<auto* Variable>
	[[nodiscard]] bool watch() const
	{
		// NOLINTNEXTLINE(cppcoreguidelines-pro-type-reinterpret-cast): the address a comparator matches
		return watch_at<std::remove_pointer_t<decltype(Variable)>>(reinterpret_cast<std::uintptr_t>(Variable));
	}

	/**
	 * @brief Sends each write to @p Object->*@p Member on SWO, as watch() above
	 *        does a variable: @p Object a static object, @p Member a pointer
	 *        to one of its type's data members, of 1, 2 or 4 bytes, aligned on
	 *        its size: not of a packed type. Not an element of an array
	 *        (refused in C++17, not in C++20).
	 */
	template<auto* Object, auto Member>
	[[nodiscard]] bool watch() const
	{
		using member = detail::member_pointer<decltype(Member)>;
		constexpr bool of_object = std::is_member_object_pointer_v<decltype(Member)> &&
		                           std::is_base_of_v<typename member::of, std::remove_cv_t<std::remove_pointer_t<decltype(Object)>>>;
		static_assert(of_object, "watch<&object, &Type::member>() takes a data member of the object's type");
		if constexpr (of_object)
		{
			// A packed type aligns its members on less than their own alignment.
			static_assert(alignof(typename member::of) >= alignof(typename member::type),
			              "a comparator watches an address aligned on its size: not a member of a packed type");
			return watch_at<typename member::type>(detail::member_address<Object, Member>());
		}
		else
		{
			return false;
		}
	}

	/**
	 * @brief Sends every exception's entry, exit and return on SWO, each with
	 *        a local timestamp; true.
	 *
	 * The DWT traces all exceptions or none: SWO's load follows the program's
	 * interrupts. A packet is about 6 bytes with its timestamp; at an 8 MHz core
	 * and 1 kHz of interrupts, 8 MBd keeps up and 2 MBd delays more timestamps;
	 * at 250 MHz, 12.5 MBd overflows (README, "Variables on SWO").
	 */
	// NOLINTNEXTLINE(readability-convert-member-functions-to-static): called through the session alone
	[[nodiscard]] bool exceptions() const
	{
		// Published before it is written: a host putting it back meanwhile
		// writes what the program is about to.
		std::uint32_t const ctrl = detail::core::word_at(detail::core::dwt_ctrl) | detail::dwt_exctrcena;
		state::ctrl_set.store(ctrl, std::memory_order_relaxed);
		state::writable(detail::core::dwt_ctrl) = ctrl;
		return true;
	}

	/**
	 * @brief Sends a tick on SWO every @p Cycles cycles, each with a local
	 *        timestamp: a reference that needs no ring.
	 *
	 * The local timestamps between two ticks add up to @p Cycles, which lets the
	 * host date and check SWO with neither the anchor nor the debug port.
	 * @p Cycles is 64 or 1024 times 1 to 16. The default, 16384, the longest,
	 * keeps the load lowest: a tick takes about 4 bytes with its timestamp, so
	 * the load follows the core clock, 2 KB/s at 8 MHz and 60 KB/s at 250 MHz.
	 * A shorter period cuts less of the stream around a loss. Returns true.
	 */
	template<std::uint32_t Cycles = detail::longest_tick>
	[[nodiscard]] bool ticks() const
	{
		constexpr std::uint32_t fields = detail::tick_fields(Cycles);
		static_assert(fields != 0, "a tick period is 64 or 1024 cycles times 1 to 16");
		// The counter's fields are written with the tick off: POSTINIT takes only then.
		std::uint32_t const ctrl = detail::core::word_at(detail::core::dwt_ctrl) & ~detail::dwt_tick_fields;
		state::ctrl_set.store(ctrl | fields, std::memory_order_relaxed); // published first, as in exceptions()
		state::writable(detail::core::dwt_ctrl) = ctrl;
		state::writable(detail::core::dwt_ctrl) = ctrl | (fields & ~detail::dwt_cycevtena);
		state::writable(detail::core::dwt_ctrl) = ctrl | fields;
		return true;
	}

	/**
	 * @brief Sets the TPIU's divisor again for a trace clock of @p TraceClock
	 *        and the baud rate start() set, checked as start() checks them;
	 *        the comparators and DWT_CTRL untouched. Returns true.
	 *
	 * Call it right after the trace clock changes; the packets sent meanwhile
	 * are lost. The baud rate stays, so a host already recording keeps reading
	 * the line; changing it takes a restart.
	 */
	template<std::uint32_t TraceClock>
	// NOLINTNEXTLINE(readability-convert-member-functions-to-static): called through the session alone
	[[nodiscard]] bool retune() const
	{
		constexpr std::uint32_t prescaler = detail::tpiu_prescaler<TraceClock, Baud>();
		state::set_prescaler(prescaler);
		state::writable(detail::core::itm_tcr) = detail::itm_on;
		return true;
	}

private:
	explicit session() = default; // explicit: not an aggregate in C++17, session{} does not compile

	/**
	 * @brief watch()'s body for a @p Type at @p address: its checks, then the
	 *        comparator set; false, nothing set, when no comparator is left.
	 *        Always inline: out of line, it adds a frame to
	 *        set_comparator()'s, and watch() its stack.
	 */
	template<typename Type>
	[[nodiscard, gnu::always_inline]] static bool watch_at(std::uintptr_t address)
	{
		static_assert(std::is_trivially_copyable_v<Type>, "the host reads the value's bytes");
		static_assert(sizeof(Type) == 1 || sizeof(Type) == 2 || sizeof(Type) == 4, "a comparator watches 1, 2 or 4 bytes");
		static_assert(alignof(Type) >= sizeof(Type), "a comparator watches an address aligned on its size");
		return state::set_comparator(detail::role::variable, address, sizeof(Type));
	}

	template<std::uint32_t TraceClock, typename Configure>
	friend bool start(Configure const& configure);
};

template<std::uint32_t TraceClock, typename Configure>
bool start(Configure const& configure)
{
	static_assert(detail::needs_data_trace<Configure>());
	using state = detail::session_state;
	using baud = typename detail::configured<Configure>::baud;
	static_assert(!std::is_void_v<baud>,
	              "start<TraceClock>(configure): configure is a function or a lambda bool(kymo::dwt::session<Baud>)");
	if constexpr (!std::is_void_v<baud>)
	{
		constexpr std::uint32_t prescaler = detail::tpiu_prescaler<TraceClock, baud::value>();
		if (state::started.exchange(true, std::memory_order_relaxed))
			return false; // the session was given: nothing touched
		enable_cycle_counter();   // the DWT on and unlocked, its cycle counter running
		state::writable(detail::core::itm_lar) = detail::core::coresight_unlock;
		state::set_prescaler(prescaler);
		state::writable(detail::core::tpiu_cspsr) = 1; // a one-bit port
		state::writable(detail::core::tpiu_sppr) = detail::tpiu_nrz;
		state::writable(detail::core::tpiu_ffcr) = detail::tpiu_formatter_off;
		// A comparator keeps its function across a system reset: the trace of the
		// program that ran before, freed.
		for (std::uint32_t n = 0; n < (detail::core::word_at(detail::core::dwt_ctrl) >> detail::dwt_numcomp_shift); ++n)
			if (detail::sends_trace(detail::function_register(n)))
				state::writable(detail::comparator(n) + detail::core::dwt_function_offset) = 0;
		// So does DWT_CTRL: its tick, the exceptions' trace, PC sampling, the
		// event counters' and the synchronisation packets, off.
		state::writable(detail::core::dwt_ctrl) &= ~detail::dwt_packet_fields;
		state::ctrl_set.store(detail::core::word_at(detail::core::dwt_ctrl), std::memory_order_relaxed);
		state::writable(detail::core::itm_tcr) = detail::itm_on;
		state::swo_baud.store(baud::value, std::memory_order_relaxed); // published last, before the session is used
		return configure(session<baud::value>{});
	}
	else
	{
		return false;
	}
}

} // namespace kymo::dwt
