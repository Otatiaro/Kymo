/**
 * @file    access_counter.hpp
 * @brief   Counts the calls to Kymo's register accessor, for the one unit of a
 *          test image that includes this: built with -finstrument-functions,
 *          which counts an inlined call too, and -fno-access-control. Even
 *          writing back the value a register holds counts, where the register
 *          read back tells nothing, nor does any under QEMU, which models
 *          neither the DWT, the ITM nor the TPIU.
 */
#pragma once

#include <kymo/registers.hpp>

#include <cstdint>

extern "C"
{
inline std::uint32_t volatile g_accesses = 0;

// NOLINTBEGIN(bugprone-reserved-identifier, cert-dcl37-c, cert-dcl51-cpp, misc-const-correctness):
// -finstrument-functions calls these names, which GCC declares with these types
[[gnu::used, gnu::no_instrument_function]] inline void __cyg_profile_func_enter(void* function, void* /*call_site*/)
{
	// NOLINTNEXTLINE(cppcoreguidelines-pro-type-reinterpret-cast): GCC passes the function's address as an object's
	if (function == reinterpret_cast<void*>(&kymo::detail::registers::writable))
		g_accesses = g_accesses + 1;
}

[[gnu::used, gnu::no_instrument_function]] inline void __cyg_profile_func_exit(void* /*function*/, void* /*call_site*/)
{
}
// NOLINTEND(bugprone-reserved-identifier, cert-dcl37-c, cert-dcl51-cpp, misc-const-correctness)
}