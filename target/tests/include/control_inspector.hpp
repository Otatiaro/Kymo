/**
 * @file    control_inspector.hpp
 * @brief   The control word, read and written by Kymo's own tests as the host
 *          does: the class kymo::detail::control names as its friend, defined
 *          here alone. An application never includes it.
 */
#pragma once

#include <kymo/control.hpp>

#include <atomic>
#include <cstdint>

namespace kymo::detail
{

struct control_inspector
{
	/** @brief The control word. */
	[[nodiscard]] static std::uint32_t word()
	{
		return control::word.load(std::memory_order_relaxed);
	}

	/** @brief Writes @p value to the control word, as the host does through the debug port. */
	static void set(std::uint32_t value)
	{
		control::word.store(value, std::memory_order_relaxed);
	}
};

} // namespace kymo::detail
