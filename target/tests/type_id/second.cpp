#include "events.hpp"

#include <kymo/type_id.hpp>

void second()
{
	ids_second[0] = kymo::detail::type_id<event_b>();   // also used in first.cpp
	ids_second[1] = kymo::detail::type_id<event_c>();
}
