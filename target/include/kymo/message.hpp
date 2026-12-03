/**
 * @file    message.hpp
 * @brief   Messages written where they happen, with no type to declare: a
 *          text and its arguments, the text in the DWARF only.
 *
 *     KYMO_LOG(trace, "pressure {} kPa, valve at {:.1f}%", pressure, opening);
 *
 * `trace` is the application's tracer. The text takes `std::format`'s
 * replacement fields, numbered in order (`{}`, `{:.1f}`) or by position
 * (`{0}`, `{1:#x}`); the arguments are integers, `bool`, `char`,
 * floating-point numbers or enumerations, copied into the event as they are.
 * The text and the arguments must agree: the compiler checks their number,
 * `kymo events` each field's specification against its argument's type.
 *
 * KYMO_LOG declares a type of its own where it is written, whose name holds
 * the line and a count of the unit's KYMO_LOG: the event is
 * `kymo::message<that type, the arguments' types...>`, which
 * `kymo::type_id` numbers like any other, and whose `kymo_text` holds the
 * text. Nothing of the text reaches the target's memory: an emit costs what
 * the emit of a structure of the same fields costs. The host names a message
 * after its function and line, `main:42`; two on one line, `main:42` and
 * `main:42#2`. Two functions of internal linkage with the same name, in two
 * units, whose KYMO_LOG share a line, a count and argument types, are one
 * type to the linker: give them different names.
 *
 * A message is in family::application, filtered as its events are.
 */
#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <type_traits>

namespace kymo
{

namespace detail
{

/** @brief @p text as an array, which the DWARF holds as its bytes. */
template<std::size_t N>
constexpr std::array<char, N> copied(char const (&text)[N])   // NOLINT(cppcoreguidelines-avoid-c-arrays,modernize-avoid-c-arrays): a string literal
{
	std::array<char, N> out{};
	for (std::size_t i = 0; i < N; ++i)
		out[i] = text[i];   // NOLINT(cppcoreguidelines-pro-bounds-constant-array-index): i < N
	return out;
}

/// What checks() finds wrong with a text, or fine.
enum class verdict : std::uint8_t
{
	fine,
	unclosed,        ///< a { with no }
	lone_brace,      ///< a } that closes nothing: }} writes one
	named,           ///< a field named: a message's are numbered
	mixed,           ///< numbered in order and by position both
	too_few_fields,  ///< more arguments than fields numbered in order
	too_many_fields, ///< more fields numbered in order than arguments
	beyond,          ///< a position past the last argument
};

/// The base a field's position is written in.
constexpr std::size_t decimal = 10;

/// A replacement field: where its text ends, past its }, and its position
/// when it is numbered by one.
struct field
{
	verdict error;
	std::size_t end;
	bool numbered;
	std::size_t position;
};

/**
 * @brief The replacement field of @p text whose { is just before @p place. The
 *        last character of @p text is its NUL.
 */
template<std::size_t N>
// NOLINTNEXTLINE(cppcoreguidelines-avoid-c-arrays,modernize-avoid-c-arrays): a string literal
constexpr field field_from(char const (&text)[N], std::size_t place)
{
	// NOLINTBEGIN(cppcoreguidelines-pro-bounds-constant-array-index): every index is below N - 1
	field out{verdict::fine, place, false, 0};
	for (; out.end + 1 < N && text[out.end] >= '0' && text[out.end] <= '9'; ++out.end)
	{
		out.numbered = true;
		out.position = (out.position * decimal) + static_cast<std::size_t>(text[out.end] - '0');
	}
	if (out.end + 1 < N && text[out.end] != ':' && text[out.end] != '}')
		out.error = verdict::named;
	while (out.end + 1 < N && text[out.end] != '}')
		++out.end;
	if (out.end + 1 >= N && out.error == verdict::fine)
		out.error = verdict::unclosed;
	++out.end;
	return out;
	// NOLINTEND(cppcoreguidelines-pro-bounds-constant-array-index)
}

/// The fields of a text so far: how many numbered in order, and whether
/// some are numbered by position.
struct tally
{
	std::size_t automatic;
	bool positional;
};

/** @brief Counts @p found in @p fields, or says what is wrong with it. */
constexpr verdict add(tally& fields, field const& found, std::size_t arguments)
{
	if (found.error != verdict::fine)
		return found.error;
	if (found.numbered)
	{
		if (fields.automatic != 0)
			return verdict::mixed;
		fields.positional = true;
		return found.position < arguments ? verdict::fine : verdict::beyond;
	}
	if (fields.positional)
		return verdict::mixed;
	++fields.automatic;
	return verdict::fine;
}

/** @brief Whether the text @p text suits @p arguments arguments. */
template<std::size_t N>
// NOLINTNEXTLINE(cppcoreguidelines-avoid-c-arrays,modernize-avoid-c-arrays): a string literal
constexpr verdict checks(char const (&text)[N], std::size_t arguments)
{
	tally fields{0, false};
	std::size_t place = 0;
	while (place + 1 < N)   // the last character is the NUL
	{
		// NOLINTBEGIN(cppcoreguidelines-pro-bounds-constant-array-index): place + 1 < N
		char const here = text[place];
		bool const doubled = place + 2 < N && text[place + 1] == here;
		// NOLINTEND(cppcoreguidelines-pro-bounds-constant-array-index)
		if (here == '}' && !doubled)
			return verdict::lone_brace;
		if (here != '{' || doubled)
		{
			place += doubled && (here == '{' || here == '}') ? 2 : 1;
			continue;
		}
		field const found = field_from(text, place + 1);
		verdict const added = add(fields, found, arguments);
		if (added != verdict::fine)
			return added;
		place = found.end;
	}
	if (fields.positional || fields.automatic == arguments)
		return verdict::fine;
	return fields.automatic < arguments ? verdict::too_few_fields : verdict::too_many_fields;
}

/// The most arguments a message takes: message has a field for each.
constexpr std::size_t most_arguments = 8;

} // namespace detail

/**
 * @brief The event of a message: its arguments, `_0` to `_7`, and its text,
 *        which @p Tag, the type KYMO_LOG declares, gives.
 */
template<typename Tag, typename... Args>
struct message;

// NOLINTBEGIN(readability-identifier-naming,bugprone-reserved-identifier,cert-dcl37-c,cert-dcl51-cpp): the fields' names are their positions, which the host reads
template<typename Tag>
struct message<Tag>
{
	static constexpr auto kymo_text = detail::copied(Tag::text());
};

template<typename Tag, typename A0>
struct message<Tag, A0>
{
	A0 _0;
	static constexpr auto kymo_text = detail::copied(Tag::text());
};

template<typename Tag, typename A0, typename A1>
struct message<Tag, A0, A1>
{
	A0 _0;
	A1 _1;
	static constexpr auto kymo_text = detail::copied(Tag::text());
};

template<typename Tag, typename A0, typename A1, typename A2>
struct message<Tag, A0, A1, A2>
{
	A0 _0;
	A1 _1;
	A2 _2;
	static constexpr auto kymo_text = detail::copied(Tag::text());
};

template<typename Tag, typename A0, typename A1, typename A2, typename A3>
struct message<Tag, A0, A1, A2, A3>
{
	A0 _0;
	A1 _1;
	A2 _2;
	A3 _3;
	static constexpr auto kymo_text = detail::copied(Tag::text());
};

template<typename Tag, typename A0, typename A1, typename A2, typename A3, typename A4>
struct message<Tag, A0, A1, A2, A3, A4>
{
	A0 _0;
	A1 _1;
	A2 _2;
	A3 _3;
	A4 _4;
	static constexpr auto kymo_text = detail::copied(Tag::text());
};

template<typename Tag, typename A0, typename A1, typename A2, typename A3, typename A4, typename A5>
struct message<Tag, A0, A1, A2, A3, A4, A5>
{
	A0 _0;
	A1 _1;
	A2 _2;
	A3 _3;
	A4 _4;
	A5 _5;
	static constexpr auto kymo_text = detail::copied(Tag::text());
};

template<typename Tag, typename A0, typename A1, typename A2, typename A3, typename A4, typename A5, typename A6>
struct message<Tag, A0, A1, A2, A3, A4, A5, A6>
{
	A0 _0;
	A1 _1;
	A2 _2;
	A3 _3;
	A4 _4;
	A5 _5;
	A6 _6;
	static constexpr auto kymo_text = detail::copied(Tag::text());
};

template<typename Tag, typename A0, typename A1, typename A2, typename A3, typename A4, typename A5, typename A6,
         typename A7>
struct message<Tag, A0, A1, A2, A3, A4, A5, A6, A7>
{
	A0 _0;
	A1 _1;
	A2 _2;
	A3 _3;
	A4 _4;
	A5 _5;
	A6 _6;
	A7 _7;
	static constexpr auto kymo_text = detail::copied(Tag::text());
};
// NOLINTEND(readability-identifier-naming,bugprone-reserved-identifier,cert-dcl37-c,cert-dcl51-cpp)

/**
 * @brief Emits the message @p Tag declares, with @p arguments, through
 *        @p Trace. KYMO_LOG calls it.
 */
template<typename Trace, typename Tag, std::size_t N, typename... Args>
// NOLINTNEXTLINE(cppcoreguidelines-avoid-c-arrays,modernize-avoid-c-arrays): the format, a string literal, which Tag already holds
[[gnu::always_inline]] inline void log([[maybe_unused]] char const (&format)[N], Args const&... arguments)
{
	constexpr detail::verdict verdict = detail::checks(Tag::text(), sizeof...(Args));
	static_assert(verdict != detail::verdict::unclosed, "KYMO_LOG: a { is not closed");
	static_assert(verdict != detail::verdict::lone_brace, "KYMO_LOG: a lone }, write }} for a brace");
	static_assert(verdict != detail::verdict::named, "KYMO_LOG: a field is {} or {N}, not named");
	static_assert(verdict != detail::verdict::mixed, "KYMO_LOG: fields numbered both in order and by position");
	static_assert(verdict != detail::verdict::too_few_fields, "KYMO_LOG: more arguments than fields");
	static_assert(verdict != detail::verdict::too_many_fields, "KYMO_LOG: more fields than arguments");
	static_assert(verdict != detail::verdict::beyond, "KYMO_LOG: a field's position is past the last argument");
	static_assert(sizeof...(Args) <= detail::most_arguments, "KYMO_LOG: at most 8 arguments");
	static_assert(((std::is_arithmetic_v<Args> || std::is_enum_v<Args>) && ...),
	              "KYMO_LOG: an argument is an integer, a bool, a char, a floating-point number or an enumeration");
	Trace::emit(message<Tag, std::remove_cv_t<Args>...>{arguments...});
}

} // namespace kymo

// NOLINTBEGIN(cppcoreguidelines-macro-usage): a type declared where the message is written needs a macro
#define KYMO_DETAIL_NAMED(line, count) kymo_log_##line##_##count
#define KYMO_DETAIL_NAME(line, count) KYMO_DETAIL_NAMED(line, count)
#define KYMO_DETAIL_FIRST_OF(first, ...) first
#define KYMO_DETAIL_FIRST(...) KYMO_DETAIL_FIRST_OF(__VA_ARGS__, unused)
#define KYMO_DETAIL_LOG(trace, tag, ...)                                                               \
	do                                                                                                 \
	{                                                                                                  \
		struct tag                                                                                     \
		{                                                                                              \
			static constexpr auto& text() { return KYMO_DETAIL_FIRST(__VA_ARGS__); }                  \
		};                                                                                             \
		::kymo::log<trace, tag>(__VA_ARGS__);                                                          \
	} while (false)

/**
 * @brief Emits a message through the tracer @p trace: its format, a string
 *        literal, then its arguments. The type it declares is named after
 *        the line and a count of the unit's KYMO_LOG, so that two on one line
 *        are two messages.
 */
#define KYMO_LOG(trace, ...) KYMO_DETAIL_LOG(trace, KYMO_DETAIL_NAME(__LINE__, __COUNTER__), __VA_ARGS__)
// NOLINTEND(cppcoreguidelines-macro-usage)
