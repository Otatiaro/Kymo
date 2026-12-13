/**
 * @file    test_clock.hpp
 * @brief   A ring's clock that the test runs: QEMU does not count cycles, and
 *          a test that checks what the host reads gives each event its own
 *          timestamp. Each read moves the clock on by @p Step first.
 *
 *     kymo::ring<16, test_clock<>> ring;
 *     test_clock<>::time = 1234;   // the next event's timestamp
 *
 *     kymo::ring<16, test_clock<10>> stepping;   // each event 10 cycles after the previous one
 */
#pragma once

#include <cstdint>

template<std::uint32_t Step = 0>
struct test_clock
{
	/// The clock's count, which the test may set.
	static inline std::uint32_t time = 0; // NOLINT(cppcoreguidelines-avoid-non-const-global-variables): the test sets it

	[[nodiscard]] static std::uint32_t now()
	{
		time += Step;
		return time;
	}
};
