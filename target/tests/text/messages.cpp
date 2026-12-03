/**
 * @file    messages.cpp
 * @brief   Messages logged by an application that only logs them: their
 *          texts must be in the DWARF and nowhere in what the target loads
 *          (no_text.py), wherever they are logged from, with whatever
 *          arguments, kymo events reading each. And what the check at compile
 *          time says of a text against its arguments.
 */
#include "../qemu/qemu.hpp"

#include "../test_trace.hpp"

#include <cstdint>

// NOLINTBEGIN(cppcoreguidelines-avoid-c-arrays,modernize-avoid-c-arrays): the host reads the texts from the DWARF
struct pressure
{
	static constexpr char kymo_text[] = "message only in the DWARF: pressure {} kPa";
};

struct valve
{
	static constexpr char kymo_text[] = "message only in the DWARF: valve at {:.1f}% for {} kPa";
};

struct started
{
	static constexpr char kymo_text[] = "message only in the DWARF: started";
};

namespace app
{
/// A message's own family.
struct alarm
{
	static constexpr kymo::family kymo_family = kymo::family::faults;
	static constexpr char kymo_text[] = "message only in the DWARF: alarm {}";
};
} // namespace app
// NOLINTEND(cppcoreguidelines-avoid-c-arrays,modernize-avoid-c-arrays)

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

// NOLINTBEGIN(cppcoreguidelines-avoid-c-arrays,modernize-avoid-c-arrays): the host reads the texts from the DWARF
struct generic_text
{
	static constexpr char kymo_text[] = "message only in the DWARF: generic {}";
};

/// In a namespace without a name.
struct hidden
{
	static constexpr char kymo_text[] = "message only in the DWARF: in a namespace without a name {}";
};
// NOLINTEND(cppcoreguidelines-avoid-c-arrays,modernize-avoid-c-arrays)

/// One text, logged from a template with arguments of two types: two events.
template<typename Value>
void generic(Value value)
{
	trace::log<generic_text>(value);
}

} // namespace

void test_main()
{
	std::uint32_t const volatile kpa = 101;
	float const volatile opening = 42.5F;
	trace::log<pressure>(kpa);
	trace::log<valve>(opening, kpa);
	trace::log<started>();
	trace::log<app::alarm>(std::int16_t{-3});
	trace::log<hidden>(std::uint8_t{4});
	generic(7);
	generic(2.5);
	auto const in_a_lambda = [](long value) { trace::log<pressure>(value); };
	in_a_lambda(9);
	qemu::finish(true);
}
