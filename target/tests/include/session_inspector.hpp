/**
 * @file    session_inspector.hpp
 * @brief   What a kymo::dwt session published for the host, read by Kymo's own
 *          tests: the class kymo::dwt::session names as its friend, defined
 *          here alone. An application never includes it.
 */
#pragma once

#include <kymo/dwt.hpp>

#include <atomic>
#include <cstdint>

namespace kymo::dwt::detail
{

struct session_inspector
{
	/** @brief The baud rate start() or retune() set, 0 before start(). */
	[[nodiscard]] static std::uint32_t swo_baud()
	{
		return session::swo_baud.load(std::memory_order_relaxed);
	}

	/** @brief DWT_CTRL as the session last left it, 0 before start(). */
	[[nodiscard]] static std::uint32_t ctrl_set()
	{
		return session::ctrl_set.load(std::memory_order_relaxed);
	}

	/** @brief A session start() did not give: what reaches a call before start(), as `->` on an empty one would. */
	[[nodiscard]] static session unstarted()
	{
		return session{};
	}
};

} // namespace kymo::dwt::detail
