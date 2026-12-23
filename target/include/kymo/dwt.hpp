/**
 * @file    dwt.hpp
 * @brief   Watch variables, exceptions and ticks on SWO. See
 *          detail/session_state.hpp for the session and its usage.
 */
#pragma once

#include <kymo/kymo.hpp>                 // IWYU pragma: export
#include <kymo/detail/session_state.hpp> // IWYU pragma: export

static_assert(kymo::dwt::detail::needs_data_trace<void>());
