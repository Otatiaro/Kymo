/** @file C++20 allows an array element as a template argument, but not as a watch. */
#include <kymo/dwt.hpp>

namespace
{
struct motor
{
	std::uint32_t speed;
};

std::uint32_t samples[2];
motor motors[2];
}

bool configure(kymo::dwt::session<2'000'000> const& swo)
{
#if defined(KYMO_TEST_MEMBER)
	return swo.watch<&motors[0], &motor::speed>();
#else
	return swo.watch<&samples[1]>();
#endif
}
