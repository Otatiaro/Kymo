/**
 * @file    messages.cpp
 * @brief   Messages written by an application that only emits them: their
 *          texts must be in the DWARF and nowhere in what the target loads
 *          (no_text.py). And what KYMO_LOG's check at compile time says of a
 *          text against its arguments.
 */
#include "../qemu/qemu.hpp"

#include "../test_trace.hpp"

#include <kymo/message.hpp>

#include <cstdint>

namespace
{

using kymo::detail::checks;
using kymo::detail::verdict;

static_assert(checks("x={} y={:.1f}", 2) == verdict::fine);
static_assert(checks("{1} {0} {1:#x}", 2) == verdict::fine);
static_assert(checks("{{}} }} plain", 0) == verdict::fine);
static_assert(checks("{}", 2) == verdict::too_few_fields);
static_assert(checks("{} {}", 1) == verdict::too_many_fields);
static_assert(checks("{} {1}", 2) == verdict::mixed);
static_assert(checks("{1} {}", 2) == verdict::mixed);
static_assert(checks("{2}", 2) == verdict::beyond);
static_assert(checks("{x}", 1) == verdict::named);
static_assert(checks("a }", 0) == verdict::lone_brace);
static_assert(checks("{:x", 1) == verdict::unclosed);
static_assert(checks("{", 1) == verdict::unclosed);

} // namespace

void test_main()
{
	std::uint32_t const volatile pressure = 101;
	float const volatile opening = 42.5F;
	KYMO_LOG(trace, "message only in the DWARF: pressure {} kPa", pressure);
	KYMO_LOG(trace, "message only in the DWARF: valve at {:.1f}% for {} kPa", opening, pressure);
	KYMO_LOG(trace, "message only in the DWARF: started");
	qemu::finish(true);
}
