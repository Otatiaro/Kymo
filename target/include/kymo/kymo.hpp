/**
 * @file    kymo.hpp
 * @brief   Kymo on the target: the application's tracer writes each event to
 *          the channel its family is routed to.
 *
 * An event is any trivially copyable struct; the host finds its layout and
 * name in the ELF, through its type id (type_id.hpp) and the DWARF.
 *
 * An event belongs to a family (control.hpp): its static member kymo_family,
 * or family::application. The control word enables families one by one, and
 * kymo::freeze() stops everything.
 *
 * A channel is a class with one member the tracer alone calls, once per
 * event, after the control word:
 *
 *     template<typename Type>
 *     void write(kymo::record<Type> const& record);
 *
 * The record gives the event's type id, record.id(), its size,
 * kymo::record<Type>::size, and its bytes: record.copy_to(buffer) copies them,
 * record.each_byte(sink) gives them one by one. A channel that sends later
 * keeps the copy, and may send several events as a group when it decides to.
 * The tracer checks every event, for every channel; nothing but the tracer
 * makes a record. The record carries no timestamp: each channel reads its own
 * clock, kymo::cycle_clock by default.
 * write() is called from any context and may be interrupted by another
 * write() to the same channel: the channel makes itself safe from that, as a
 * ring does without a lock.
 *
 * A ring (ring.hpp) is the channel the host drains through the debug port.
 * Another sends each event elsewhere: the README's "Channels" has one that
 * sends each event as a packet, on a UART, which a test compiles and runs.
 *
 * The application declares its channels and routes each family to one by
 * overloading `channel`; tracer gives it `emit`:
 *
 *     inline kymo::ring<256> os;
 *     inline kymo::ring<64> app;
 *
 *     struct trace : kymo::tracer<trace>
 *     {
 *         static constexpr auto& channel(kymo::on<kymo::family::application>) { return app; }
 *         template<kymo::family F>
 *         static constexpr auto& channel(kymo::on<F>) { return os; }
 *     };
 *
 *     trace::emit(event);
 *
 * Each channel is a static object, and each overload constexpr: the tracer
 * evaluates it once, at compile time, and writes to the object it names then,
 * so a route chosen at run time does not compile.
 *
 * A family with no overload does not compile once one of its events is
 * emitted; the generic overload routes every family not named. The host
 * reads rings only; reading a stream is planned.
 *
 * A duration is a pair of events: trace::begin(event) opens it, trace::end<Event>()
 * closes it, and `auto open = trace::scope(event);` closes it when `open`
 * goes out of scope. An end closes the last duration of its type still open,
 * wherever it was opened: durations of a type nest. With a key, an end closes
 * the one of its type opened with the same key, in any order:
 *
 *     trace::begin(batch{id, count}, buffer);
 *     trace::end<batch>(buffer);
 *
 * The wire carries begin_of<Event>, end_of<Event>, keyed_begin_of<Event> and
 * keyed_end_of<Event>; the host pairs them by their names in the DWARF.
 *
 * A ring's timestamps come from its clock, by default the DWT cycle counter
 * (clock.hpp), which the program runs with kymo::enable_cycle_counter()
 * (DEMCR.TRCENA, DWT_CTRL.CYCCNTENA). Reading it needs privilege: an
 * unprivileged thread (FreeRTOS-MPU, Zephyr's user mode) that emits faults.
 */
#pragma once

#include <kymo/clock.hpp>     // IWYU pragma: export
#include <kymo/control.hpp>   // IWYU pragma: export
#include <kymo/registers.hpp> // IWYU pragma: export
#include <kymo/ring.hpp>      // IWYU pragma: export
#include <kymo/type_id.hpp>   // IWYU pragma: export

#include <algorithm>
#include <array>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <type_traits>
#include <utility>

namespace kymo
{

/** @brief Opens a duration of @p Event, its fields those of @p event. */
template<typename Event>
struct begin_of
{
	static constexpr family kymo_family = family_of<Event>;
	Event event;
};

namespace detail
{

/** @brief Whether a payload of @p Payload is written as an event of @p Type:
 *         @p Type itself, or the begin of a duration, whose payload is the
 *         event it opens. */
template<typename Type, typename Payload>
constexpr bool writes_as = std::is_same_v<Type, Payload>;

template<typename Event>
constexpr bool writes_as<begin_of<Event>, Event> = true;

/** @brief Whether @p Channel's write() takes a bare payload of @p Payload: a
 *         channel to another contract than kymo::record's, which a record
 *         would reach in place of the event. */
template<typename Channel, typename Payload, typename = void>
constexpr bool takes_payload = false;

template<typename Channel, typename Payload>
constexpr bool takes_payload<Channel, Payload,
                             std::void_t<decltype(std::declval<Channel&>().write(std::declval<Payload const&>()))>> = true;

} // namespace detail

/** @brief Closes the last duration of @p Event still open. */
template<typename Event>
struct end_of
{
	static constexpr family kymo_family = family_of<Event>;
};

/** @brief Opens a duration of @p Event under a key of the application's. */
template<typename Event>
struct keyed_begin_of
{
	/** @brief The duration of @p opened under @p key: each member by its name,
	 *         and the padding around the event zeroed, which a channel would
	 *         otherwise copy from whatever the stack held. */
	[[gnu::always_inline]] keyed_begin_of(std::uint32_t key, Event const& opened) : kymo_key{key}, event{opened}
	{
		// An empty event's byte and padding are not sent (detail::payload_size).
		if constexpr (!std::is_empty_v<Event> && sizeof(keyed_begin_of) != sizeof(kymo_key) + sizeof(Event))
		{
			// NOLINTBEGIN(cppcoreguidelines-pro-type-reinterpret-cast,cppcoreguidelines-pro-bounds-pointer-arithmetic): this object's own bytes
			auto* const first = reinterpret_cast<std::byte*>(this);
			auto* const opened_at = reinterpret_cast<std::byte*>(&event);
			std::fill(first + sizeof(kymo_key), opened_at, std::byte{});
			std::fill(opened_at + sizeof(Event), first + sizeof(keyed_begin_of), std::byte{});
			// NOLINTEND(cppcoreguidelines-pro-type-reinterpret-cast,cppcoreguidelines-pro-bounds-pointer-arithmetic)
		}
	}

	static constexpr family kymo_family = family_of<Event>;
	// NOLINTBEGIN(misc-non-private-member-variables-in-classes): the wire's fields, which the host reads by name
	std::uint32_t kymo_key;
	Event event;
	// NOLINTEND(misc-non-private-member-variables-in-classes)
};

/** @brief Closes the duration of @p Event opened under the same key. */
template<typename Event>
struct keyed_end_of
{
	static constexpr family kymo_family = family_of<Event>;
	std::uint32_t kymo_key;
};

namespace detail
{

/** @brief Bytes a channel is given of a payload of @p Type: none of an empty
 *         event, whose one byte holds no value, nor of the begin of one; the
 *         key alone of a keyed begin of one, the rest being that byte and
 *         padding. */
template<typename Type>
constexpr std::size_t payload_size = std::is_empty_v<Type> ? 0 : sizeof(Type);

template<typename Event>
constexpr std::size_t payload_size<begin_of<Event>> = payload_size<Event>;

template<typename Event>
constexpr std::size_t payload_size<keyed_begin_of<Event>> =
	std::is_empty_v<Event> ? sizeof(std::uint32_t) : sizeof(keyed_begin_of<Event>);

} // namespace detail

/** @brief The tag a tracer's `channel` overloads take, one per family. */
template<family Which>
struct on
{
};

namespace detail
{

/** @brief Whether @p Trace routes @p Which with a call the compiler can
 *         evaluate: the reference it gives is then checked by emit_as(). */
template<typename Trace, family Which, typename = void>
constexpr bool routed_at_compile_time = false;

template<typename Trace, family Which>
constexpr bool routed_at_compile_time<Trace, Which,
                                      std::enable_if_t<(static_cast<void>(Trace::channel(on<Which>{})), true)>> = true;

} // namespace detail

template<typename Trace>
struct tracer;

/**
 * @brief An event of @p Type as the tracer hands it to a channel's write():
 *        made by the tracer alone, after the control word and its checks.
 *
 * A channel copies what it needs of the record, and keeps no reference to it
 * nor its std::addressof past its write(): it dies when write() returns, and a
 * use after that is undefined behaviour, which nothing can detect. The
 * README's "Requirements and limits" lists what compiles around the tracer on
 * purpose, specialising kymo::tracer first.
 */
template<typename Type>
class record
{
public:
	/// Bytes of the payload: sizeof(Type), but no byte of an empty event
	/// (detail::payload_size); begin_of<Event> is laid out as Event.
	static constexpr std::size_t size = detail::payload_size<Type>;

	/// The type id of @p Type, as the host reads it.
	[[nodiscard, gnu::always_inline]] std::uint16_t id() const noexcept { return detail::type_id<Type>(); }

	/** @brief Copies the payload into @p buffer, an array of std::byte,
	 *         std::uint8_t or char, from its element @p At on: does not compile
	 *         when it does not fit. */
	template<std::size_t At = 0, typename Byte, std::size_t Count>
	[[gnu::always_inline]] void copy_to(std::array<Byte, Count>& buffer) const noexcept
	{
		copy<At, Count>(buffer.data());
	}

	/** @brief The same, into a C array. */
	template<std::size_t At = 0, typename Byte, std::size_t Count>
	[[gnu::always_inline]] void copy_to(Byte (&buffer)[Count]) const noexcept   // NOLINT(cppcoreguidelines-avoid-c-arrays,modernize-avoid-c-arrays): the caller's
	{
		copy<At, Count>(&buffer[0]);
	}

	/** @brief Calls @p sink with each byte of the payload, in order: for a
	 *         channel that sends them as they come, with no copy. */
	template<typename Sink>
	[[gnu::always_inline]] void each_byte(Sink sink) const
	{
		// By value: a reference would give the sink the payload's address.
		for (std::size_t index = 0; index != size; ++index)
			sink(std::byte{payload[index]});   // NOLINT(cppcoreguidelines-pro-bounds-pointer-arithmetic): within the payload
	}

	// Kept past write(), a record would write stale bytes elsewhere.
	void operator&() const = delete;
	record(record const&) = delete;
	record(record&&) = delete;
	record& operator=(record const&) = delete;
	record& operator=(record&&) = delete;
	~record() = default;

private:
	[[gnu::always_inline]] explicit record(std::byte const* bytes) noexcept : payload{bytes} {}

	/// The payload's first byte: valid until write() returns.
	[[nodiscard, gnu::always_inline]] std::byte const* bytes() const noexcept { return payload; }

	/** @brief Copies the payload into the @p Count elements at @p buffer, from element @p At on. */
	template<std::size_t At, std::size_t Count, typename Byte>
	[[gnu::always_inline]] void copy([[maybe_unused]] Byte* buffer) const noexcept
	{
		static_assert(std::is_same_v<Byte, std::byte> || std::is_same_v<Byte, std::uint8_t> || std::is_same_v<Byte, char>,
		              "a payload is copied to an array of std::byte, std::uint8_t or char, not const");
		static_assert(At <= Count && size <= Count - At, "the payload does not fit in the buffer");
		if constexpr (size != 0)
			std::memcpy(buffer + At, payload, size);   // NOLINT(cppcoreguidelines-pro-bounds-pointer-arithmetic): within the buffer
	}

	std::byte const* payload;
	template<typename Trace>
	friend struct tracer;
	template<std::size_t Slots, typename Clock>
	friend class ring;   // copies the payload word by word
};

/**
 * @brief Gives @p Trace, the application's tracer, `emit`. @p Trace routes
 *        each family with a static constexpr `channel(on<F>)` that returns
 *        the channel, a static object.
 */
template<typename Trace>
struct tracer
{
	/**
	 * @brief Writes @p event to its family's channel, unless its family is
	 *        disabled or the trace frozen. Safe from any priority, any context.
	 */
	template<typename Event>
	[[gnu::always_inline]] static void emit(Event const& event)
	{
		emit_as<Event>(event);
	}

	/**
	 * @brief Opens a duration of @p Event, as emit() writes an event: the
	 *        payload of begin_of<Event> is @p event itself, written in place.
	 */
	template<typename Event>
	[[gnu::always_inline]] static void begin(Event const& event)
	{
		static_assert(sizeof(begin_of<Event>) == sizeof(Event) && alignof(begin_of<Event>) == alignof(Event),
		              "begin_of<Event> is laid out as Event");
		emit_as<begin_of<Event>>(event);
	}

	/** @brief Opens a duration of @p Event under @p key. */
	template<typename Event>
	[[gnu::always_inline]] static void begin(Event const& event, std::uint32_t key)
	{
		emit(keyed_begin_of<Event>(key, event));
	}

	/** @brief Closes the last duration of @p Event still open. */
	template<typename Event>
	[[gnu::always_inline]] static void end()
	{
		emit(end_of<Event>{});
	}

	/** @brief Closes the duration of @p Event opened under @p key. */
	template<typename Event>
	[[gnu::always_inline]] static void end(std::uint32_t key)
	{
		emit(keyed_end_of<Event>{key});
	}

	/** @brief A duration of @p Event, closed when it goes out of scope. */
	template<typename Event>
	class [[nodiscard]] scoped
	{
	public:
		scoped(scoped const&) = delete;
		scoped(scoped&&) = delete;
		scoped& operator=(scoped const&) = delete;
		scoped& operator=(scoped&&) = delete;
		[[gnu::always_inline]] ~scoped() { end<Event>(); }

	private:
		[[gnu::always_inline]] explicit scoped(Event const& event) { begin(event); }
		friend tracer;
	};

	/** @brief Opens a duration of @p Event, closed at the end of the scope. */
	template<typename Event>
	[[gnu::always_inline]] static scoped<Event> scope(Event const& event)
	{
		return scoped<Event>{event};
	}

private:
	/**
	 * @brief Writes @p payload as an event of @p Type, to the channel of
	 *        @p Type's family, unless that family is disabled or the trace frozen.
	 */
	template<typename Type, typename Payload>
	[[gnu::always_inline]] static void emit_as(Payload const& payload)
	{
		static_assert(detail::writes_as<Type, Payload>, "a payload is written as its own type, or as begin_of it");
		static_assert(std::is_trivially_copyable_v<Payload>, "an event is copied byte for byte");
		static_assert(detail::routed_at_compile_time<Trace, family_of<Type>>,
		              "a family's channel is a static object, which a constexpr channel() returns");
		// constexpr, so that the object written is the one the check above saw: called at run time, a channel() that
		// tests __builtin_is_constant_evaluated() could return another.
		constexpr auto& channel = Trace::channel(on<family_of<Type>>{});
		static_assert(!detail::takes_payload<decltype(channel), Payload>,
		              "a channel's write takes a kymo::record, never the bare event");
		if (!detail::control::enabled<family_of<Type>>())
			return;
		// NOLINTNEXTLINE(cppcoreguidelines-pro-type-reinterpret-cast): an event is copied byte for byte, which aliasing allows
		channel.write(record<Type>{reinterpret_cast<std::byte const*>(&payload)});
	}

	tracer() = default;
	friend Trace;
};

namespace detail
{

/**
 * @brief Emits @p event through @p Trace, refused at build time when it has
 *        padding, which a channel would copy from whatever the stack held:
 *        the one way an adapter emits, so that each event it emits is checked.
 *        An empty event is let through: no channel is sent its one byte.
 */
template<typename Trace, typename Event>
[[gnu::always_inline]] inline void emit_unpadded(Event const& event)
{
	static_assert(std::is_empty_v<Event> || std::has_unique_object_representations_v<Event>,
	              "an adapter's event has no padding: every byte is a field's");
	Trace::emit(event);
}

} // namespace detail

} // namespace kymo
