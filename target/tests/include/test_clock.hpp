/**
 * @file    test_clock.hpp
 * @brief   A ring's clock that the test sets: QEMU does not count cycles, and
 *          a test that checks what the host reads gives each event its own
 *          timestamp.
 *
 *     kymo::ring<16, test_clock> ring;
 *     test_clock::time = 1234;   // the next event's timestamp
 */
#pragma once

#include <cstdint>

struct test_clock
{
	/// What now() reads.
	static inline std::uint32_t time = 0; // NOLINT(cppcoreguidelines-avoid-non-const-global-variables): the test sets it

	[[nodiscard]] static std::uint32_t now()
	{
		return time;
	}
};
