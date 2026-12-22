/**
 * @file    kymo_freertos_trace.hpp
 * @brief   The application's tracer, which the adapter's unit includes by
 *          this name: every family to one ring of 256 slots.
 */
#pragma once

#include <kymo/kymo.hpp>

inline kymo::ring<256> trace_ring;

struct trace : kymo::tracer<trace>
{
	template<kymo::family F>
	static constexpr auto& channel(kymo::on<F> /*family*/)
	{
		return trace_ring;
	}
};

namespace kymo::freertos
{
using trace = ::trace;
}
