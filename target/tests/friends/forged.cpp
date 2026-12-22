// Include just the header granting access. No other header may complete its friends.
#include KYMO_HEADER

#if defined(RING_INSPECTOR)
namespace kymo::detail
{
struct ring_inspector
{
	static auto read(ring<16> const& r) { return r.write_index.load(); }
};
}
#elif defined(CONTROL_INSPECTOR)
namespace kymo::detail
{
struct control_inspector
{
	static auto read() { return control::word.load(); }
};
}
#elif defined(SESSION_INSPECTOR) || defined(SESSION_STATE_INSPECTOR)
namespace kymo::dwt::detail
{
struct session_inspector
{
#if defined(SESSION_STATE_INSPECTOR)
	static auto read() { return session_state::started.load(); }
#else
	static auto make() { return session<1>{}; }
#endif
};
}
#elif defined(REGISTER_INSPECTOR)
namespace kymo::detail
{
struct register_inspector
{
	static void write() { registers::writable(dwt_ctrl) = 0; }
};
}
#elif defined(SESSION_STATE)
namespace kymo::dwt::detail
{
class session_state
{
	static void write() { kymo::detail::registers::writable(kymo::detail::dwt_ctrl) = 0; }
};
}
#elif defined(COUNTER)
void kymo::enable_cycle_counter() { detail::registers::writable(detail::dwt_ctrl) = 0; }
#elif defined(WORD)
namespace kymo::detail
{
std::uint32_t word_at(std::uintptr_t) noexcept { return 0; }
}
#elif defined(ANCHOR)
namespace kymo::detail
{
template<std::size_t S, typename C>
std::uintptr_t anchor_address(ring<S, C> const&) noexcept { return 0; }
}
#elif defined(ENABLE)
template<kymo::family F>
void kymo::enable() {}
#elif defined(DISABLE)
template<kymo::family F>
void kymo::disable() {}
#elif defined(FREEZE)
void kymo::freeze() {}
#elif defined(FAULT)
kymo::fault kymo::detail::capture_fault(void const*, std::uint32_t) noexcept { return {}; }
#elif defined(FAULT_STACK)
kymo::fault kymo::detail::capture_fault(void const*, std::uint32_t, task_stack) noexcept { return {}; }
#elif defined(FAULT_WITHOUT_TASK)
kymo::fault kymo::detail::capture_fault_without_task(void const*, std::uint32_t) noexcept { return {}; }
#elif defined(TRACER)
template<typename Trace>
struct kymo::tracer {};
#elif defined(TRACE)
// Trace is the application's own type, not a forward declaration in Kymo.
struct Trace {};
struct impostor
{
	using result = decltype(kymo::tracer<Trace>::emit_as<Trace>(Trace{}));
};
#elif defined(RING)
template<std::size_t Slots, typename Clock>
class kymo::ring {};
#elif defined(SESSION)
template<std::uint32_t Baud>
class kymo::dwt::session {};
#elif defined(START)
template<std::uint32_t Clock, typename Configure>
bool kymo::dwt::start(Configure const&) { return false; }
#else
#error "unknown friend"
#endif
