#include "inspect.hpp"

#include <ring_inspector.hpp>

#include <cstdint>

std::uint32_t write_index(packet_ring const& ring)
{
	return inspect::write_index(ring);
}
