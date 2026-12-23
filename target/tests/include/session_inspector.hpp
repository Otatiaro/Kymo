/**
 * @file    session_inspector.hpp
 * @brief   What a kymo::dwt session published for the host, and start()'s guard,
 *          for Kymo's own tests built with -fno-access-control.
 */
#pragma once

#include <kymo/dwt.hpp>

#include <atomic>
#include <cstdint>

namespace kymo::dwt::detail
{

struct session_inspector
{
	/** @brief The baud rate start() set, 0 before start(). */
	[[nodiscard]] static std::uint32_t swo_baud()
	{
		return session_state::swo_baud.load(std::memory_order_relaxed);
	}

	/** @brief DWT_CTRL as the session last left it, 0 before start(). */
	[[nodiscard]] static std::uint32_t ctrl_set()
	{
		return session_state::ctrl_set.load(std::memory_order_relaxed);
	}

	/** @brief The guard as a reset leaves it: the next start() gives the session. */
	static void forget_start()
	{
		session_state::started.store(false, std::memory_order_relaxed);
	}
};

} // namespace kymo::dwt::detail
