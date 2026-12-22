/**
 * @file    member.cpp
 * @brief   record.cpp's events, written to rings that are members of static
 *          objects (member.hpp), for the host to record each by its name.
 */
#include "events.hpp"
#include "member.hpp"
#include "../qemu/qemu.hpp"

#include <ring_inspector.hpp>

#include <cstdint>

namespace
{

/// Events in each burst, and loop rounds in each pause.
constexpr std::uint32_t burst = 64;
constexpr std::uint32_t pause = 200000;

} // namespace

void test_main()
{
	for (std::uint32_t n = 0;; ++n)
	{
		emit_numbered<app::to_own>(n, inspect::write_index(app::own.events));
		emit_numbered<app::to_heir>(n, inspect::write_index(app::heir.events));
		emit_numbered<app::to_nest>(n, inspect::write_index(app::nest.inner.events));
		count_opened();
		if (n / burst % 2 == 1)
			for (std::uint32_t volatile k = 0; k < pause; k = k + 1)
			{
			}
	}
}
