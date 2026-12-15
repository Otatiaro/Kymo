/**
 * @file    dwt.hpp
 * @brief   Watch variables, exceptions and ticks on SWO. See
 *          detail/session_state.hpp for the session and its usage.
 */
#pragma once

#if !defined(__ARM_ARCH_8M_MAIN__) && !defined(__ARM_ARCH_8_1M_MAIN__) && !defined(__ARM_ARCH_7M__) && \
	!defined(__ARM_ARCH_7EM__)
#error "kymo/dwt.hpp needs ARMv7-M or ARMv8-M Mainline: the DWT data trace"
#endif

#include <kymo/kymo.hpp>                 // IWYU pragma: export
#include <kymo/detail/session_state.hpp> // IWYU pragma: export
