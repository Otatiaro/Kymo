/**
 * @file    members.cpp
 * @brief   A static object whose data members the host names and reads from
 *          the DWARF as watched members (members.py): members of a base
 *          class, signed, unsigned, a float, and a bit-field, which is no
 *          member a comparator watches.
 *
 * The image does not run: members.py writes a capture of SWO alone that
 * watches the members, with this ELF, and reads it back. It emits an event
 * so that the host finds its type ids.
 */
#include "../qemu/qemu.hpp"

#include "../test_trace.hpp"

#include <cstdint>

namespace members
{

/// A base class: its members are the object's.
struct base_part
{
	std::uint8_t flags;   // offset 0
	std::int8_t mode;     // offset 1
	std::int16_t current; // offset 2
};

/// The watched object's type.
struct motor : base_part
{
	std::uint32_t steps; // offset 4
	float speed;         // offset 8
	std::uint32_t phase : 4; // in the word at offset 12
	std::uint32_t rest : 28;
};

static_assert(sizeof(motor) == 16, "members.py reads the members at their offsets");

/// The static object members.py watches.
[[gnu::used]] motor axis;

/// An event, so that the image holds type ids.
struct started
{
	std::uint32_t steps;
};

} // namespace members

void test_main()
{
	trace::emit(members::started{members::axis.steps});
	qemu::finish(true);
}
