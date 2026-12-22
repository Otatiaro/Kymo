/**
 * @file    core.cpp
 * @brief   A core without the DWT's data trace, a Cortex-M23: kymo.hpp alone
 *          compiles (KYMO_TEST_VARIANT_WITHOUT_START); start(), which it
 *          brings, does not (KYMO_TEST_VARIANT_START), nor does dwt.hpp
 *          (KYMO_TEST_VARIANT_HEADER) (target/tests/CMakeLists.txt,
 *          dwt-core-<variant>).
 */
#include <kymo/kymo.hpp>
#if defined(KYMO_TEST_VARIANT_HEADER)
#include <kymo/dwt.hpp>
#endif

bool configure();

bool configure()
{
#if defined(KYMO_TEST_VARIANT_START)
	return kymo::dwt::start<8'000'000>([](kymo::dwt::session<2'000'000>) { return true; });
#elif defined(KYMO_TEST_VARIANT_WITHOUT_START) || defined(KYMO_TEST_VARIANT_HEADER)
	return true;
#else
#error "a KYMO_TEST_VARIANT_* names the variant"
#endif
}
