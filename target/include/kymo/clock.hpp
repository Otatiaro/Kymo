/**
 * @file    clock.hpp
 * @brief   The clock a ring timestamps its events with by default: the DWT
 *          cycle counter, which the program runs with
 *          kymo::enable_cycle_counter() (kymo.hpp).
 *
 * Reading it needs privilege: an unprivileged thread (FreeRTOS-MPU, Zephyr's
 * user mode) that emits faults.
 */
#pragma once

#include <cstdint>

namespace kymo
{

namespace detail
{
/// Address of DWT_CYCCNT, the cycle counter (ARMv7-M and ARMv8-M).
constexpr std::uintptr_t dwt_cyccnt = 0xE0001004;
} // namespace detail

/** @brief The DWT cycle counter, as a ring's clock. */
struct cycle_clock
{
	/** @brief The cycle counter, as it reads now. */
	[[nodiscard, gnu::always_inline]] static std::uint32_t now()
	{
		// NOLINTNEXTLINE(cppcoreguidelines-pro-type-reinterpret-cast,performance-no-int-to-ptr): a register at a fixed address
		return *reinterpret_cast<std::uint32_t const volatile*>(detail::dwt_cyccnt);
	}
};

} // namespace kymo
