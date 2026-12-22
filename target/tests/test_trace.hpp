/**
 * @file    test_trace.hpp
 * @brief   The tests' tracer: every family to one ring of 16 slots, small so
 *          that events keep running past its end.
 *
 * The ring's timestamps are the cycle counter's, which the cost bench and the
 * H743 image read. A test that checks what the host reads sets each timestamp
 * itself (QEMU does not count cycles): it defines KYMO_TEST_SETS_TIME before
 * including this header, and the ring runs on test_clock<>.
 */
#pragma once

#include <kymo/kymo.hpp>   // IWYU pragma: export

#include <test_clock.hpp>   // IWYU pragma: export

#include <cstdint>

/// Slots of the tests' ring.
constexpr std::uint32_t ring_slots = 16;

#ifdef KYMO_TEST_SETS_TIME
/// The ring's clock, set by the test.
using trace_clock = test_clock<>;
#else
/// The ring's clock, the cycle counter.
using trace_clock = kymo::cycle_clock;
#endif

/// The ring the host drains.
inline kymo::ring<ring_slots, trace_clock> trace_ring;

/** @brief Routes every family to trace_ring. */
struct trace : kymo::tracer<trace>
{
	template<kymo::family F>
	static constexpr auto& channel(kymo::on<F> /*family*/)
	{
		return trace_ring;
	}
};
