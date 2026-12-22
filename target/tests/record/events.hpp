/**
 * @file    events.hpp
 * @brief   The events of the record images, each carrying its own ring index
 *          and values worked out from it, as record.py expects them.
 */
#pragma once

#include "../test_trace.hpp"

#include <array>
#include <cstdint>

struct one
{
	std::uint32_t index;
};

struct two
{
	std::uint32_t index;
	std::array<std::uint32_t, 3> words;
};

struct four
{
	std::uint32_t index;
	std::array<std::uint32_t, 10> words;
};

/** @brief The type of the @p n th event: one, two and four in turn. */
inline std::uint32_t type_of(std::uint32_t n)
{
	switch (n % 3)
	{
	case 0:
		return kymo::detail::type_id<one>();
	case 1:
		return kymo::detail::type_id<two>();
	default:
		return kymo::detail::type_id<four>();
	}
}

/**
 * @brief Emits the @p n th event, with the values of @p index: the index the
 *        ring @p Trace writes to gives it, provided nothing else emits before
 *        it reserves.
 */
template<typename Trace = trace>
inline void emit_numbered(std::uint32_t n, std::uint32_t index)
{
	switch (n % 3)
	{
	case 0:
		Trace::emit(one{index});
		break;
	case 1:
		Trace::emit(two{index, {index + 1, index + 2, index + 3}});
		break;
	default:
	{
		four event{index, {}};
		for (std::uint32_t k = 0; k < event.words.size(); ++k)
			event.words[k] = (index * 10) + k;
		Trace::emit(event);
		break;
	}
	}
}
