/**
 * @file    control.hpp
 * @brief   The control word: which event families are recorded, in one
 *          32-bit word that every emit reads.
 *
 * Bit n enables the family whose value is n. A writer tests its event's bit
 * and records nothing when it is clear. Freezing clears every bit: nothing is
 * recorded until a family is enabled again.
 *
 * The host writes the word through the debug port, at the address the ELF
 * gives for kymo::detail::control::word (an aligned 32-bit write is atomic
 * with respect to the core), then reads it back. To restore a filter after a
 * freeze, the host keeps the value it wrote: the target keeps no copy.
 *
 * The application changes the word with enable(), disable() and freeze(),
 * from any context, and with nothing else. A write by the host while the
 * application changes the word may be lost, as the core's exclusive monitor
 * does not see the debug port: the host's read back shows it.
 *
 * Keeping a recording after a fault is the application's job: enable() after
 * a freeze records again and overwrites the oldest events. An application
 * that freezes on a fault stops there, or resets once the host has read the
 * ring.
 *
 * From reset the word enables every family but kernel, constant-initialised
 * with no startup code: a board with no host attached records them. The RTOS's
 * own machinery matters to whoever works on the RTOS, and costs every path
 * that crosses it.
 *
 * A writer that loads the word just before a freeze still writes its event
 * after it. That event is timestamped like any other.
 */
#pragma once

#include <atomic>
#include <cstdint>
#include <type_traits>

namespace kymo
{

/** @brief Event families; the value is the family's bit in the control word. */
enum class family : std::uint8_t
{
	scheduling,   ///< a task takes or leaves the core, idle, creation, end, priority
	causality,    ///< a task becomes ready and why, starts waiting, is notified
	interrupts,   ///< entry and exit of the application's interrupt handlers
	exclusion,    ///< mutexes, priority inheritance, masked sections
	faults,       ///< traps, asserts, hardware faults
	application,  ///< marks, intervals, values, text
	kernel,       ///< the RTOS's own machinery: its tick, service calls, context switch interrupt
};

namespace detail
{

/// The number of families.
constexpr std::uint32_t families = static_cast<std::uint32_t>(family::kernel) + 1;

/** @brief Whether @p which is recorded from reset. */
[[nodiscard]] constexpr bool recorded_at_reset(family which)
{
	return which != family::kernel;
}

/** @brief The bit of @p which in the control word. */
[[nodiscard]] constexpr std::uint32_t bit(family which)
{
	return 1U << static_cast<std::uint32_t>(which);
}

/** @brief The bit of @p Which, which must be an enumerator: anything else does not compile. */
template<family Which>
[[nodiscard]] constexpr std::uint32_t named_bit()
{
	static_assert(static_cast<std::uint32_t>(Which) < families,
	              "not a kymo::family: an enumerator, for enable<F>(), disable<F>() and an event's kymo_family");
	return bit(Which);
}

/** @brief The control word from reset: the bits of the families recorded_at_reset() names. */
[[nodiscard]] constexpr std::uint32_t control_at_reset() noexcept
{
	std::uint32_t word = 0;
	for (std::uint32_t value = 0; value < families; ++value)
		if (recorded_at_reset(static_cast<family>(value)))
			word |= bit(static_cast<family>(value));
	return word;
}

/** @brief The family of @p Event, behind kymo::family_of: its second parameter
 *         selects the specialisation, and is not the caller's. */
template<typename Event, typename = void>
struct family_trait
{
	static constexpr family value = family::application;
};

template<typename Event>
struct family_trait<Event, std::void_t<decltype(Event::kymo_family)>>
{
	static constexpr family value = Event::kymo_family;
};

class control;

/// The control word's state, to Kymo's own tests: defined by them alone (target/tests/include).
struct control_inspector;

} // namespace detail

/**
 * @brief The family of @p Event: its static member kymo_family, or
 *        family::application when it has none.
 *
 * A static member takes no room in the event; the host reads it from DWARF.
 */
template<typename Event>
constexpr family family_of = detail::family_trait<Event>::value;

/**
 * @brief Records the events of @p Which. Safe from any priority, any context.
 *
 * The family is a template argument, so a value outside the enumeration,
 * kymo::family{40} for one, does not compile.
 */
template<family Which>
inline void enable();

/**
 * @brief Stops recording the events of @p Which. Safe from any priority, any context.
 *
 * The family is a template argument, so a value outside the enumeration does
 * not compile.
 */
template<family Which>
inline void disable();

/** @brief Stops all recording. Safe from any priority, any context, a fault handler included. */
[[gnu::always_inline]] inline void freeze();

namespace detail
{

/** @brief The control word, written by enable(), disable() and freeze() alone, and by the host. */
class control
{
public:
	/** @brief Whether the events of @p Which are recorded: the tracer's test, one load. */
	template<family Which>
	[[nodiscard, gnu::always_inline]] static bool enabled() noexcept
	{
		return (word.load(std::memory_order_relaxed) & named_bit<Which>()) != 0;
	}

private:
	/// The control word: a contract with the host, which finds it in the ELF
	/// and writes it through the debug port.
	// NOLINTNEXTLINE(cppcoreguidelines-avoid-non-const-global-variables): written by the program and by the host
	static inline std::atomic<std::uint32_t> word{control_at_reset()};

	template<family Which>
	friend void kymo::enable();
	template<family Which>
	friend void kymo::disable();
	friend void kymo::freeze();
	friend struct control_inspector; // Kymo's own tests (target/tests/include)
};

} // namespace detail

template<family Which>
inline void enable()
{
	detail::control::word.fetch_or(detail::named_bit<Which>(), std::memory_order_relaxed);
}

template<family Which>
inline void disable()
{
	detail::control::word.fetch_and(~detail::named_bit<Which>(), std::memory_order_relaxed);
}

[[gnu::always_inline]] inline void freeze()
{
	detail::control::word.store(0, std::memory_order_relaxed);
}

} // namespace kymo
