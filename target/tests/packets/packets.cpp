/**
 * @file    packets.cpp
 * @brief   A channel that is not a ring, in one image with a ring: the
 *          README's uart_channel, sending each event as a packet into a
 *          buffer instead of a UART. CMakeLists.txt copies the channel from
 *          the README into the build, as uart_channel.hpp: the README's code
 *          is the code this test runs.
 *
 * The tracer routes the application family to the packets and every other
 * family to a ring. The image emits an event, opens and closes durations of
 * every form, emits an event of another family, then disables the
 * application family and emits again. It checks each packet byte for byte
 * against the event the test emitted: its type id, its timestamp (the
 * channel's clock steps by 10) and its payload; that the event of another
 * family reached the ring and not the packets; and that nothing was sent
 * once the family was disabled.
 */
#include "../qemu/qemu.hpp"

#include <kymo/kymo.hpp>
#include <ring_inspector.hpp>
#include <test_clock.hpp>

#include <array>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <type_traits>

namespace
{

/// What the channel sent, written from the thread alone: its first sent_size bytes.
std::array<std::byte, 256> sent{};

/// How many bytes the channel sent.
std::size_t sent_size = 0;

/** @brief The application's uart_send, which the README's channel calls: the
 *         bytes go out, here into sent, or are dropped when it is full. */
void uart_send(std::byte const* bytes, std::size_t count)
{
	if (count > sent.size() - sent_size)
		return;
	std::memcpy(&sent[sent_size], bytes, count);
	sent_size += count;
}

#include <uart_channel.hpp>   // the README's uart_channel, as CMakeLists.txt copies it

/// The README's routing, compiled: each family to the channel it names.
namespace readme
{
#include <uart_routing.hpp>   // as CMakeLists.txt copies it
static_assert(std::is_same_v<decltype(trace::channel(kymo::on<kymo::family::application>{})), uart_channel<>&>,
              "the README routes the application family to the UART");
static_assert(std::is_same_v<decltype(trace::channel(kymo::on<kymo::family::scheduling>{})), kymo::ring<256>&>,
              "the README routes every other family to a ring");
} // namespace readme

/// Each channel's clock: each read 10 cycles after the previous one.
using step_clock = test_clock<10>;

/// Bytes of a packet before the payload: the type id (2), the timestamp (4).
constexpr std::size_t packet_header = 6;

uart_channel<step_clock> packets;

/// The ring of every family but the application's.
kymo::ring<16, step_clock> os_ring;

/** @brief Routes the application family to the packets, every other to the ring. */
struct trace : kymo::tracer<trace>
{
	static auto& channel(kymo::on<kymo::family::application> /*family*/) { return packets; }

	template<kymo::family F>
	static auto& channel(kymo::on<F> /*family*/)
	{
		return os_ring;
	}
};

/// An application event: to the packets.
struct job
{
	std::uint32_t number;
	std::uint32_t size;
};

/// An empty application event: a packet with no payload.
struct idle
{
};

/// A scheduling event: to the ring.
struct switched
{
	static constexpr kymo::family kymo_family = kymo::family::scheduling;
	std::uint32_t task;
};

constexpr std::uint32_t key = 0xC0FFEEU;

/// Where the next packet starts in what the channel sent.
std::size_t cursor = 0;

/// The timestamp the next packet carries.
std::uint32_t next_time = 0;

[[noreturn]] void fail(char const* what)
{
	qemu::write("FAIL: ");
	qemu::write(what);
	qemu::write("\n");
	qemu::finish(false);
}

/**
 * @brief Checks the next packet: an event of @p Type whose payload is
 *        @p payload's first @p Bytes, at the next timestamp. An empty event,
 *        and the begin of one, has no payload: its packet is the header alone.
 */
template<typename Type, typename Payload, std::size_t Bytes = std::is_empty_v<Payload> ? 0 : sizeof(Payload)>
void expect(Payload const& payload, char const* what)
{
	static_assert(sizeof(Payload) == sizeof(Type));
	constexpr std::size_t size = packet_header + Bytes;
	if (sent_size - cursor < size)
		fail(what);
	std::array<std::byte, size> expected{};
	std::uint16_t const id = kymo::detail::type_id<Type>();
	next_time += 10;
	std::memcpy(expected.data(), &id, sizeof id);
	std::memcpy(&expected[2], &next_time, sizeof next_time);
	std::memcpy(&expected[packet_header], &payload, Bytes);
	if (std::memcmp(&sent[cursor], expected.data(), size) != 0)
		fail(what);
	cursor += size;
}

} // namespace

void test_main()
{
	job const first{1, 100};
	job const second{2, 200};
	job const third{3, 300};

	trace::emit(first);
	trace::begin(second);
	trace::begin(third, key);
	trace::end<job>(key);
	trace::end<job>();
	{
		auto const open = trace::scope(first);
	}
	trace::begin(idle{});
	trace::end<idle>();
	trace::begin(idle{}, key);
	trace::emit(switched{7});
	kymo::disable<kymo::family::application>();
	trace::emit(second);

	expect<job>(first, "emit");
	expect<kymo::begin_of<job>>(second, "begin");
	expect<kymo::keyed_begin_of<job>>(kymo::keyed_begin_of<job>(key, third), "begin with a key");
	expect<kymo::keyed_end_of<job>>(kymo::keyed_end_of<job>{key}, "end with a key");
	expect<kymo::end_of<job>>(kymo::end_of<job>{}, "end");
	expect<kymo::begin_of<job>>(first, "scope's begin");
	expect<kymo::end_of<job>>(kymo::end_of<job>{}, "scope's end");
	expect<kymo::begin_of<idle>>(idle{}, "begin of an empty event");
	expect<kymo::end_of<idle>>(kymo::end_of<idle>{}, "end of an empty event");
	expect<kymo::keyed_begin_of<idle>, kymo::keyed_begin_of<idle>, sizeof key>(kymo::keyed_begin_of<idle>(key, idle{}),
	                                                                           "begin of an empty event with a key: the key alone");
	if (sent_size != cursor)
		fail("a packet after the application family was disabled, or of another family");
	if (inspect::write_index(os_ring) != 1)
		fail("the scheduling event in the ring");
	qemu::write("packets: ");
	qemu::write_unsigned(static_cast<std::uint32_t>(cursor));
	qemu::write(" bytes, as emitted\n");
	qemu::finish(true);
}
