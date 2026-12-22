/**
 * @file    member_unit.cpp
 * @brief   A second unit that uses the objects of member.hpp; and a ring and
 *          an object that --gc-sections removes, with the one function that
 *          names them: their debug information stays, the host lists neither.
 */
#include "member.hpp"

namespace app
{

inline kymo::ring<ring_slots> removed;
inline box removed_box;

struct to_removed : kymo::tracer<to_removed>
{
	static constexpr auto& channel(kymo::on<kymo::family::application> /*family*/) { return removed; }
	template<kymo::family F>
	static constexpr auto& channel(kymo::on<F> /*family*/) { return removed_box.channel(); }
};

/** @brief Never called. */
void uncalled()
{
	to_removed::emit(one{0});
	++removed_box.opened;
}

} // namespace app

void count_opened()
{
	++app::own.opened;
	++app::heir.opened;
	++app::nest.inner.opened;
}
