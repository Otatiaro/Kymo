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

// Where a message is written, each of which the host must resolve: kymo
// events reads every one of them.
template<typename Value>
void generic(Value value)
{
	KYMO_LOG(trace, "message only in the DWARF: generic {}", value);
}

void helper(std::int16_t value)
{
	KYMO_LOG(trace, "message only in the DWARF: in a namespace without a name {}", value);
}

} // namespace

struct motor
{
	std::uint8_t speed;

	void step(std::uint32_t count) const
	{
		KYMO_LOG(trace, "message only in the DWARF: speed {} for {}", speed, count);
	}
};

void test_main()
{
	std::uint32_t const volatile pressure = 101;
	float const volatile opening = 42.5F;
	KYMO_LOG(trace, "message only in the DWARF: pressure {} kPa", pressure);
	KYMO_LOG(trace, "message only in the DWARF: valve at {:.1f}% for {} kPa", opening, pressure);
	KYMO_LOG(trace, "message only in the DWARF: started");
	generic(7);
	generic(2.5);
	helper(-3);
	motor{4}.step(pressure);
	auto const in_a_lambda = [](long value) { KYMO_LOG(trace, "message only in the DWARF: in a lambda {}", value); };
	in_a_lambda(9);
	// NOLINTNEXTLINE(readability-braces-around-statements,readability-isolate-declaration): two on one line
	if (pressure > 100) { KYMO_LOG(trace, "message only in the DWARF: high {}", pressure); } else { KYMO_LOG(trace, "message only in the DWARF: low {}", pressure); }
	qemu::finish(true);
}
