/**
 * @file    misuse.cpp
 * @brief   A channel receives a kymo::record from the tracer alone, checked
 *          the same for every channel, ring or not. With no macro, the use
 *          the README shows compiles; each KYMO_TEST_VARIANT_<VARIANT> is a
 *          misuse that must not compile (CMakeLists.txt gives the error each
 *          one must give).
 */
#include <kymo/kymo.hpp>

#include <array>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <optional>

/// An application event: to the packets.
struct small
{
	std::uint32_t n;
};

/// An application event of three slots.
struct large
{
	std::array<std::uint32_t, 9> words;
};

/// A scheduling event: to the ring.
struct tick
{
	static constexpr kymo::family kymo_family = kymo::family::scheduling;
	std::uint32_t n;
};

inline kymo::ring<16> app_ring;

/** @brief The README's uart_channel, reduced: each event as a packet, and a copy of it to the ring. */
struct packet_channel
{
	template<typename Type>
	void write(kymo::record<Type> const& record)
	{
		std::array<std::byte, 2 + kymo::record<Type>::size> packet{};
		std::uint16_t const id = record.id();
		std::memcpy(packet.data(), &id, sizeof id);
		record.template copy_to<2>(packet);
		last = packet[0];
		app_ring.write(record);   // passed on while write() runs: allowed
#ifdef KYMO_TEST_VARIANT_REPLAYED
		static std::optional<kymo::record<Type>> kept;
		kept.emplace(record);
#endif
#ifdef KYMO_TEST_VARIANT_KEPT_BYTES
		[[maybe_unused]] static std::byte const* kept = nullptr;
		kept = record.bytes();
#endif
#ifdef KYMO_TEST_VARIANT_KEPT_ADDRESS
		[[maybe_unused]] static kymo::record<Type> const* kept = nullptr;
		kept = &record;
#endif
#ifdef KYMO_TEST_VARIANT_TOO_SMALL
		std::array<std::byte, 2 + kymo::record<Type>::size - 1> small_buffer{};
		record.template copy_to<2>(small_buffer);
#endif
#ifdef KYMO_TEST_VARIANT_PAST_END
		std::array<std::byte, kymo::record<Type>::size> passed{};
		record.template copy_to<kymo::record<Type>::size + 1>(passed);
#endif
#ifdef KYMO_TEST_VARIANT_WIDE_BUFFER
		std::array<std::uint32_t, 2 + kymo::record<Type>::size> wide{};
		record.copy_to(wide);
#endif
#ifdef KYMO_TEST_VARIANT_CONST_BUFFER
		std::array<std::byte const, 2 + kymo::record<Type>::size> constant{};
		record.copy_to(constant);
#endif
#ifdef KYMO_TEST_VARIANT_VIEW_BUFFER
		// Its elements are elsewhere, as a std::span's: its own size says nothing of their number.
		struct
		{
			std::byte* first;
			std::size_t count;
			std::byte* data() { return first; }
			std::size_t size() const { return count; }
		} view{packet.data(), packet.size()};
		record.copy_to(view);
#endif
	}

	std::byte last{};
};

inline packet_channel packets;

#ifdef KYMO_TEST_VARIANT_OLD_CHANNEL
/** @brief A channel to the contract before kymo::record. */
struct old_channel
{
	template<typename Type, typename Payload = Type>
	void write(Payload const& payload)
	{
		std::memcpy(&last, &payload, sizeof last);
	}

	std::uint32_t last = 0;
};

inline old_channel old;
#endif

#ifdef KYMO_TEST_VARIANT_GENERIC_CHANNEL
/** @brief A channel whose write() takes anything: handed a record, it would send the record's own bytes. */
struct generic_channel
{
	template<typename Payload>
	void write(Payload const& payload)
	{
		std::memcpy(&last, &payload, sizeof last);
	}

	std::uint32_t last = 0;
};

inline generic_channel old;
#endif

#if defined(KYMO_TEST_VARIANT_OLD_CHANNEL) || defined(KYMO_TEST_VARIANT_GENERIC_CHANNEL)
/// A kernel event: to the old channel.
struct kernel_event
{
	static constexpr kymo::family kymo_family = kymo::family::kernel;
	std::uint32_t n;
};
#endif

struct trace : kymo::tracer<trace>
{
	static constexpr auto& channel(kymo::on<kymo::family::application> /*family*/) { return packets; }

#if defined(KYMO_TEST_VARIANT_OLD_CHANNEL) || defined(KYMO_TEST_VARIANT_GENERIC_CHANNEL)
	static constexpr auto& channel(kymo::on<kymo::family::kernel> /*family*/) { return old; }
#endif

	template<kymo::family F>
	static constexpr auto& channel(kymo::on<F> /*family*/)
	{
		return app_ring;
	}

#ifdef KYMO_TEST_VARIANT_MISMATCHED
	/// A friend of tracer writing a payload as another type.
	static void mismatched(std::uint32_t n) { emit_as<small>(large{{n}}); }
#endif
};

/** @brief A static object that holds a channel, which a tracer routes to as to any other. */
struct board
{
	packet_channel serial;
};

inline board held;

struct member_trace : kymo::tracer<member_trace>
{
	template<kymo::family F>
	static constexpr auto& channel(kymo::on<F> /*family*/)
	{
		return held.serial;
	}
};

#if defined(KYMO_TEST_VARIANT_NOT_CONSTEXPR) || defined(KYMO_TEST_VARIANT_POINTED) || defined(KYMO_TEST_VARIANT_STATIC_LOCAL)
/// The ring of the moment, known at run time alone: it may be on a stack.
inline kymo::ring<16>* pointed = &app_ring;

/** @brief A tracer whose channel() names no static object at compile time. */
struct misrouted : kymo::tracer<misrouted>
{
	template<kymo::family F>
#if defined(KYMO_TEST_VARIANT_NOT_CONSTEXPR)
	static auto& channel(kymo::on<F> /*family*/)
	{
		return app_ring;
	}
#elif defined(KYMO_TEST_VARIANT_POINTED)
	static constexpr auto& channel(kymo::on<F> /*family*/)
	{
		return *pointed;
	}
#else
	static auto& channel(kymo::on<F> /*family*/)
	{
		static kymo::ring<16> local;
		return local;
	}
#endif
};
#endif

#ifdef KYMO_TEST_VARIANT_NOT_COPYABLE
/// An event that is not copied byte for byte.
struct owner
{
	~owner() { n = 0; }
	std::uint32_t n;
};
#endif

#ifdef KYMO_TEST_VARIANT_TOO_LARGE
/// A scheduling event larger than the ring.
struct huge
{
	static constexpr kymo::family kymo_family = kymo::family::scheduling;
	std::array<std::uint32_t, 64> words;
};
#endif

void write(std::uint32_t n);

void write(std::uint32_t n)
{
	trace::emit(small{n});
	trace::begin(small{n});
	trace::begin(small{n}, n);
	trace::end<small>(n);
	trace::end<small>();
	{
		auto const open = trace::scope(small{n});
	}
	trace::emit(tick{n});
	trace::begin(tick{n});
	trace::begin(tick{n}, n);
	trace::end<tick>(n);
	trace::end<tick>();
	{
		auto const open = trace::scope(tick{n});
	}
	member_trace::emit(small{n});
#if defined(KYMO_TEST_VARIANT_NOT_CONSTEXPR) || defined(KYMO_TEST_VARIANT_POINTED) || defined(KYMO_TEST_VARIANT_STATIC_LOCAL)
	misrouted::emit(small{n});
#endif
#ifdef KYMO_TEST_VARIANT_FORGED
	std::array<std::byte, sizeof(small)> bytes{};
	app_ring.write(kymo::record<small>{bytes.data()});
#endif
#ifdef KYMO_TEST_VARIANT_MISMATCHED
	trace::mismatched(n);
#endif
#ifdef KYMO_TEST_VARIANT_NOT_COPYABLE
	trace::emit(owner{n});
#endif
#if defined(KYMO_TEST_VARIANT_OLD_CHANNEL) || defined(KYMO_TEST_VARIANT_GENERIC_CHANNEL)
	trace::emit(kernel_event{n});
#endif
#ifdef KYMO_TEST_VARIANT_TOO_LARGE
	trace::emit(huge{});
#endif
}
