/**
 * @file    ring_inspector.hpp
 * @brief   A ring's state, read and set by Kymo's own tests: the class
 *          kymo::ring names as its friend, defined here alone. An application
 *          never includes it.
 */
#pragma once

#include <kymo/ring.hpp>

#include <array>
#include <atomic>
#include <cstddef>
#include <cstdint>

namespace kymo::detail
{

struct ring_inspector
{
	/** @brief The next index @p ring reserves. */
	template<std::size_t Slots, typename Clock>
	[[nodiscard]] static std::uint32_t write_index(ring<Slots, Clock> const& ring)
	{
		return ring.write_index.load(std::memory_order_acquire);
	}

	/** @brief The writers @p ring lapped, modulo 2^32. */
	template<std::size_t Slots, typename Clock>
	[[nodiscard]] static std::uint32_t lapped(ring<Slots, Clock> const& ring)
	{
		return ring.lapped.load(std::memory_order_acquire);
	}

	/** @brief Moves @p ring's write index to @p index, nothing written yet: a test that runs it past 2^32. */
	template<std::size_t Slots, typename Clock>
	static void start_at(ring<Slots, Clock>& ring, std::uint32_t index)
	{
		ring.write_index.store(index, std::memory_order_relaxed);
	}

	/** @brief @p ring's slots. */
	template<std::size_t Slots, typename Clock>
	[[nodiscard]] static std::array<slot, Slots> const& slots(ring<Slots, Clock> const& ring)
	{
		return ring.slots;
	}

	/** @brief The header @p Ring gives the slot at @p index, of an event whose type id is @p type. */
	template<typename Ring>
	[[nodiscard]] static constexpr std::uint32_t header(std::uint32_t type, std::uint32_t index, bool head)
	{
		return type | (head ? head_bit : 0) | (Ring::lap_of(index) << lap_shift);
	}

	/** @brief Where the write index lies in a @p Ring, as the host reads it. */
	template<typename Ring>
	[[nodiscard]] static constexpr std::size_t write_index_offset()
	{
		return offsetof(Ring, write_index);
	}

	/** @brief Where the slots start in a @p Ring, as the host reads them. */
	template<typename Ring>
	[[nodiscard]] static constexpr std::size_t slots_offset()
	{
		return offsetof(Ring, slots);
	}
};

} // namespace kymo::detail

/// The tests' name for it.
using inspect = kymo::detail::ring_inspector;
