/**
 * @file    misuse.cpp
 * @brief   enable<F>() and disable<F>() take a family named by the
 *          enumeration. With no macro, every family compiles; each
 *          KYMO_TEST_VARIANT_<VARIANT> is a misuse that must not compile
 *          (CMakeLists.txt gives the error each one must give).
 */
#include <kymo/control.hpp>

void use()
{
	kymo::enable<kymo::family::scheduling>();
	kymo::enable<kymo::family::causality>();
	kymo::enable<kymo::family::interrupts>();
	kymo::enable<kymo::family::exclusion>();
	kymo::enable<kymo::family::faults>();
	kymo::enable<kymo::family::application>();
	kymo::enable<kymo::family::kernel>();
	kymo::disable<kymo::family::scheduling>();
	kymo::disable<kymo::family::causality>();
	kymo::disable<kymo::family::interrupts>();
	kymo::disable<kymo::family::exclusion>();
	kymo::disable<kymo::family::faults>();
	kymo::disable<kymo::family::application>();
	kymo::disable<kymo::family::kernel>();

#ifdef KYMO_TEST_VARIANT_ENABLE_OUTSIDE
	kymo::enable<kymo::family{40}>();
#endif
#ifdef KYMO_TEST_VARIANT_DISABLE_OUTSIDE
	kymo::disable<kymo::family{40}>();
#endif
#ifdef KYMO_TEST_VARIANT_ENABLE_NEXT
	kymo::enable<kymo::family{7}>();
#endif
#ifdef KYMO_TEST_VARIANT_ENABLE_ARGUMENT
	kymo::enable(kymo::family::application);
#endif
#ifdef KYMO_TEST_VARIANT_DISABLE_ARGUMENT
	kymo::disable(kymo::family::application);
#endif
}
