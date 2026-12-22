/**
 * @file    session.cpp
 * @brief   The DWT is configured through the session start() passes, once, and
 *          only as its checks allow. Built with KYMO_TEST_VARIANT_STARTED, the
 *          use the README shows compiles; with any other KYMO_TEST_VARIANT_*,
 *          one misuse, which must not compile (target/tests/CMakeLists.txt,
 *          dwt-session-<variant>).
 */
#include <kymo/dwt.hpp>

#include <cstdint>

kymo::ring<16> trace_ring;
std::int32_t position;
std::uint64_t wide;

struct motor
{
	std::int16_t current;
	std::uint16_t steps;
	std::uint64_t total;
};

struct gauge
{
	std::uint32_t level;
};

struct [[gnu::packed]] frame
{
	std::uint8_t tag;
	std::uint32_t value; // at offset 1
};

motor axis;
frame packed_frame;

void configure();
bool configured(kymo::dwt::session<2'000'000> swo);

bool configured(kymo::dwt::session<2'000'000> swo)
{
	return swo.ticks();
}

void configure()
{
#if defined(KYMO_TEST_VARIANT_STARTED)
	static std::uint16_t level; // a static local is a static variable
	static motor spindle;       // and a static local object's member a member of a static object
	bool on = kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		return swo.watch<&position>() && swo.anchor<&trace_ring>() && swo.watch<&level>() // in any order
		       && swo.watch<&axis, &motor::steps>() && swo.watch<&spindle, &motor::current>() && swo.exceptions() &&
		       swo.ticks() && swo.ticks<1024>() && swo.retune<64'000'000>();
	});
	on = kymo::dwt::start<8'000'000>(configured) && on; // a function
	on = kymo::dwt::start<8'000'000>([&on](kymo::dwt::session<2'000'000>) noexcept { return on; }) && on;
	(void)on;
#elif defined(KYMO_TEST_VARIANT_FORGED)
	(void)kymo::dwt::session<2'000'000>{}.ticks();
#elif defined(KYMO_TEST_VARIANT_STATIC_CALL)
	(void)kymo::dwt::session<2'000'000>::exceptions();
#elif defined(KYMO_TEST_VARIANT_STARTED_WRITTEN)
	kymo::dwt::detail::session_state::started.store(false);
#elif defined(KYMO_TEST_VARIANT_NO_CONFIGURATION)
	(void)kymo::dwt::start<8'000'000>();
#elif defined(KYMO_TEST_VARIANT_GENERIC)
	(void)kymo::dwt::start<8'000'000>([](auto swo) { return swo.ticks(); });
#elif defined(KYMO_TEST_VARIANT_DISCARDED)
	kymo::dwt::start<8'000'000>(configured);
#elif defined(KYMO_TEST_VARIANT_UNCHECKED)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		swo.watch<&position>();
		return true;
	});
#elif defined(KYMO_TEST_VARIANT_LOCAL)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		std::int32_t local{};
		(void)swo.watch<&local>();
		return true;
	});
#elif defined(KYMO_TEST_VARIANT_LOCAL_RING)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		kymo::ring<16> ring;
		(void)swo.anchor<&ring>();
		return true;
	});
#elif defined(KYMO_TEST_VARIANT_NOT_A_RING)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		(void)swo.anchor<&position>();
		return true;
	});
#elif defined(KYMO_TEST_VARIANT_WIDE)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		(void)swo.watch<&wide>();
		return true;
	});
#elif defined(KYMO_TEST_VARIANT_TICK_PERIOD)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		(void)swo.ticks<100>();
		return true;
	});
#elif defined(KYMO_TEST_VARIANT_BAUD_ZERO)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<0>) { return true; });
#elif defined(KYMO_TEST_VARIANT_SWAPPED)
	(void)kymo::dwt::start<2'000'000>([](kymo::dwt::session<8'000'000>) { return true; });
#elif defined(KYMO_TEST_VARIANT_INEXACT)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<3'000'000>) { return true; });
#elif defined(KYMO_TEST_VARIANT_TOO_SLOW)
	(void)kymo::dwt::start<250'000'000>([](kymo::dwt::session<25'000>) { return true; }); // a whole divisor, 10 000
#elif defined(KYMO_TEST_VARIANT_RETUNE_INEXACT)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		(void)swo.retune<9'000'000>(); // 2 MBd, start()'s, out of 9 MHz
		return true;
	});
#elif defined(KYMO_TEST_VARIANT_RETUNE_UNCHECKED)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		swo.retune<16'000'000>();
		return true;
	});
#elif defined(KYMO_TEST_VARIANT_RETUNE_BAUD)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		(void)swo.retune<16'000'000, 4'000'000>(); // the baud rate is start()'s
		return true;
	});
#elif defined(KYMO_TEST_VARIANT_MEMBER_LOCAL)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		motor local{};
		(void)swo.watch<&local, &motor::steps>();
		return true;
	});
#elif defined(KYMO_TEST_VARIANT_MEMBER_WIDE)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		(void)swo.watch<&axis, &motor::total>();
		return true;
	});
#elif defined(KYMO_TEST_VARIANT_MEMBER_OTHER)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		(void)swo.watch<&axis, &gauge::level>();
		return true;
	});
#elif defined(KYMO_TEST_VARIANT_MEMBER_PACKED)
	(void)kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000> swo) {
		(void)swo.watch<&packed_frame, &frame::value>();
		return true;
	});
#elif defined(KYMO_TEST_VARIANT_BAUD_WRITTEN)
	kymo::dwt::detail::session_state::swo_baud.store(0);
#elif defined(KYMO_TEST_VARIANT_CONTROL_WRITTEN)
	kymo::detail::control::word.store(0);
#elif defined(KYMO_TEST_VARIANT_PRESCALER_WRITTEN)
	kymo::dwt::detail::session_state::set_prescaler(0); // the TPIU's divisor, the ITM off
#elif defined(KYMO_TEST_VARIANT_COMPARATOR_WRITTEN)
	(void)kymo::dwt::detail::session_state::set_comparator(kymo::dwt::detail::role::anchor, 0x2000'0001, 3); // the anchor's comparator taken
#elif defined(KYMO_TEST_VARIANT_WORD_WRITTEN)
	kymo::detail::word_at(0xE0040010) = 0; // the TPIU's divisor changed
#elif defined(KYMO_TEST_VARIANT_FUNCTION_WRITTEN)
	kymo::dwt::detail::function_register(0) = 0; // a comparator freed
#else
#error "a KYMO_TEST_VARIANT_* names the variant"
#endif
}
