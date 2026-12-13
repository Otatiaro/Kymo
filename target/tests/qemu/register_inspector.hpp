#pragma once

#include <kymo/registers.hpp>

namespace kymo::detail
{

/// Register access for test startup, timing and checks before start().
struct register_inspector
{
	[[nodiscard]] static std::uint32_t volatile& word_at(std::uintptr_t address) noexcept
	{
		return registers::writable(address);
	}
};

} // namespace kymo::detail
