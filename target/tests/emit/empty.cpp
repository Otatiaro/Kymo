/**
 * @file    empty.cpp
 * @brief   An empty event copies no byte into the ring: emitted, opened,
 *          opened under a key or closed, the slot's payload words keep what
 *          they held, all but a key, which is written.
 *
 * Each slot is first filled by a one-slot event whose payload words are a
 * mark. The stack below the emits is filled with another pattern, so that a
 * byte copied from it (the empty event's one byte, the padding after it)
 * would show. Then each form of an empty event lands on one of those slots,
 * and the slot is read through the inspector: its header and timestamp
 * written, its payload words the mark, but the key of a keyed begin.
 */
#include "../qemu/qemu.hpp"

#include "../test_trace.hpp"

#include <ring_inspector.hpp>

#include <array>
#include <cstdint>

namespace
{

/// An empty event.
struct idle
{
};

/// Fills a slot's payload words with the mark.
struct filler
{
	std::array<std::uint32_t, 2> words;
};

static_assert(kymo::detail::slots_for<filler> == 1);

constexpr std::uint32_t mark = 0xA5A5A5A5U;
constexpr std::uint8_t stack_pattern = 0x5A;
constexpr std::uint32_t key = 0xC0FFEEU;

[[noreturn]] void fail(char const* what)
{
	qemu::write("FAIL: ");
	qemu::write(what);
	qemu::write("\n");
	qemu::finish(false);
}

/** @brief Fills the stack the emits below will use with stack_pattern. */
[[gnu::noinline]] void paint_stack()
{
	std::array<std::uint8_t volatile, 256> bytes{};
	for (std::uint8_t volatile& byte : bytes)
		byte = stack_pattern;
}

/** @brief Each form of an empty event, one slot each. */
[[gnu::noinline]] void emit_empty()
{
	trace::emit(idle{});
	trace::begin(idle{});
	trace::begin(idle{}, key);
	trace::end<idle>();
	trace::end<idle>(key);
}

/**
 * @brief Checks the slot at @p index: an event of @p Type, its payload words
 *        the mark but the first, @p first.
 */
template<typename Type>
void expect(std::uint32_t index, std::uint32_t first, char const* what)
{
	kymo::detail::slot const& slot = inspect::slots(trace_ring)[index % ring_slots];
	std::uint32_t const type = kymo::detail::type_id<Type>();
	if (slot.header.load() != inspect::header<decltype(trace_ring)>(type, index, true))
		fail(what);
	if (slot.words[1] != first || slot.words[2] != mark)
		fail(what);
}

} // namespace

void test_main()
{
	for (std::uint32_t i = 0; i < ring_slots; ++i)
		trace::emit(filler{{mark, mark}});
	std::uint32_t const index = inspect::write_index(trace_ring);
	paint_stack();
	emit_empty();
	if (inspect::write_index(trace_ring) != index + 5)
		fail("one slot per empty event");

	expect<idle>(index, mark, "emit: a byte copied into the slot");
	expect<kymo::begin_of<idle>>(index + 1, mark, "begin: a byte copied into the slot");
	expect<kymo::keyed_begin_of<idle>>(index + 2, key, "begin with a key: other than the key copied into the slot");
	expect<kymo::end_of<idle>>(index + 3, mark, "end: a byte copied into the slot");
	expect<kymo::keyed_end_of<idle>>(index + 4, key, "end with a key: other than the key copied into the slot");
	qemu::write("empty events: no byte copied\n");
	qemu::finish(true);
}
