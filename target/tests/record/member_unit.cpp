/**
 * @file    member_unit.cpp
 * @brief   A second unit that uses the objects of member.hpp.
 */
#include "member.hpp"

void count_opened()
{
	++app::own.opened;
	++app::heir.opened;
	++app::nest.inner.opened;
}
