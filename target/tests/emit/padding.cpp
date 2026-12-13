/**
 * @file    padding.cpp
 * @brief   A duration opened under a key copies no byte of the stack into the
 *          ring: the padding keyed_begin_of puts after the key (an event
 *          aligned to 8 bytes) or after the event (an event of a size not a
 *          multiple of 4) is written as zeros.
 *
 * The stack below the begins is first filled with a pattern, so that a byte
 * copied from it would show; each slot is read back through the inspector.
 */
#include "../qemu/qemu.hpp"

#include "../test_trace.hpp"

#include <ring_inspector.hpp>

#include <array>
#include <cstdint>

namespace
{

/// An event of one byte: three bytes of padding after it in a keyed begin.
struct small
{
	std::uint8_t value;
};

/// An event aligned to 8 bytes: four bytes of padding after the key.
struct wide
{
	std::uint64_t value;
};

static_assert(sizeof(kymo::keyed_begin_of<small>) == 8, "the key, the byte, three bytes of padding");
static_assert(sizeof(kymo::keyed_begin_of<wide>) == 16, "the key, four bytes of padding, the event");

constexpr std::uint8_t stack_pattern = 0x5A;
constexpr std::uint32_t key = 0xC0FFEEU;
constexpr std::uint8_t small_value = 0x81;
constexpr std::uint64_t wide_value = 0x0123456789ABCDEFULL;

[[noreturn]] void fail(char const* what)
{
	qemu::write("FAIL: ");
	qemu::write(what);
	qemu::write("\n");
	qemu::finish(false);
}

/** @brief Fills the stack the begins below will use with stack_pattern. */
[[gnu::noinline]] void paint_stack()
{
	std::array<std::uint8_t volatile, 256> bytes{};
	for (std::uint8_t volatile& byte : bytes)
		byte = stack_pattern;
}

/** @brief Each event opened under a key, one after the other. */
[[gnu::noinline]] void begin_keyed()
{
	trace::begin(small{small_value}, key);
	trace::begin(wide{wide_value}, key);
}

/** @brief The payload words of the slot at @p index, which must be the head of an event of @p Type. */
template<typename Type>
std::array<std::uint32_t, kymo::detail::slot_words> const& head(std::uint32_t index, char const* what)
{
	kymo::detail::slot const& slot = inspect::slots(trace_ring)[index % ring_slots];
	if (slot.header.load() != inspect::header<decltype(trace_ring)>(kymo::detail::type_id<Type>(), index, true))
		fail(what);
	return slot.words;
}

} // namespace

void test_main()
{
	std::uint32_t const index = inspect::write_index(trace_ring);
	paint_stack();
	begin_keyed();
	if (inspect::write_index(trace_ring) != index + 3)
		fail("one slot for small, two for wide");

	auto const& small_words = head<kymo::keyed_begin_of<small>>(index, "small: not a keyed begin");
	if (small_words[1] != key || small_words[2] != small_value)
		fail("small: other than the key and the byte, zeros after it");

	auto const& wide_words = head<kymo::keyed_begin_of<wide>>(index + 1, "wide: not a keyed begin");
	if (wide_words[1] != key || wide_words[2] != 0)
		fail("wide: other than the key and zeros after it");
	auto const& rest = inspect::slots(trace_ring)[(index + 2) % ring_slots].words;
	if (rest[0] != static_cast<std::uint32_t>(wide_value) || rest[1] != static_cast<std::uint32_t>(wide_value >> 32U))
		fail("wide: the event");
	qemu::write("keyed begins: their padding zeroed\n");
	qemu::finish(true);
}
