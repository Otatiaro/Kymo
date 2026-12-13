/**
 * @file    write.cpp
 * @brief   A ring is written through its tracer alone, each payload as its
 *          own type or as the begin of a duration of it. Built with
 *          KYMO_TEST_DIRECT, the program writes to the ring itself, past the
 *          control word: it must not compile. With KYMO_TEST_MISMATCHED, a
 *          friend of the ring writes a payload as another type: it must not
 *          compile either. With neither, it compiles.
 */
#include <kymo/kymo.hpp>

#include <array>
#include <cstdint>

inline kymo::ring<16> app_ring;

struct trace : kymo::tracer<trace>
{
	template<kymo::family F>
	static auto& channel(kymo::on<F> /*family*/)
	{
		return app_ring;
	}
};

struct small
{
	std::uint32_t n;
};

struct large
{
	std::array<std::uint32_t, 9> words;   ///< a payload of three slots
};

/// The class a ring names as its friend for Kymo's tests, here to reach write.
struct kymo::detail::ring_inspector
{
	static void write(std::uint32_t n)
	{
#ifdef KYMO_TEST_MISMATCHED
		app_ring.write<small>(large{{n}});
#else
		app_ring.write<kymo::begin_of<small>>(small{n});
#endif
	}
};

void write(std::uint32_t n);

void write(std::uint32_t n)
{
	trace::emit(small{n});
	trace::begin(small{n});
	trace::end<small>();
	kymo::detail::ring_inspector::write(n);
#ifdef KYMO_TEST_DIRECT
	app_ring.write<small>(small{n});
#endif
}
