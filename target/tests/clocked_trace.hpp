/**
 * @file    clocked_trace.hpp
 * @brief   The tracer of the tests that check what the host reads: every
 *          family to one ring of 16 slots, as test_trace.hpp, its timestamps
 *          set by the test (test_clock.hpp): QEMU does not count cycles.
 */
#pragma once

#include <kymo/kymo.hpp>   // IWYU pragma: export

#include <test_clock.hpp>   // IWYU pragma: export

#include <cstdint>

/// Slots of the tests' ring.
constexpr std::uint32_t ring_slots = 16;

/// The ring the host drains.
inline kymo::ring<ring_slots, test_clock> trace_ring;

/** @brief Routes every family to trace_ring. */
struct trace : kymo::tracer<trace>
{
	template<kymo::family F>
	static auto& channel(kymo::on<F> /*family*/)
	{
		return trace_ring;
	}
};
