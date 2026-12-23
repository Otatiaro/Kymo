/**
 * @file    main.cpp
 * @brief   Two tasks: one reads a pressure and logs it, as an event of the
 *          application with its text, the other waits for it.
 */
#include <kymo_freertos_trace.hpp>

#include <FreeRTOS.h>
#include <task.h>

#include <cstdint>

/// What the application logs: its fields are curves on the host, its text
/// what kymo decode writes. The text is in the DWARF only.
struct pressure
{
	std::uint32_t kpa;
	float valve;
	static constexpr char kymo_text[] = "pressure {kpa} kPa, valve at {valve:.1f}%";
};

namespace
{

TaskHandle_t consumer;

void sampler(void* /*unused*/)
{
	for (std::uint32_t n = 0;; ++n)
	{
		trace::emit(pressure{100 + (n % 7), static_cast<float>(n % 100)});
		xTaskNotifyGive(consumer);
		vTaskDelay(10);
	}
}

void waiter(void* /*unused*/)
{
	for (;;)
		ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
}

} // namespace

int main() // external: the C++ entry point
{
	kymo::enable_cycle_counter();
	xTaskCreate(waiter, "waiter", configMINIMAL_STACK_SIZE, nullptr, 2, &consumer);
	xTaskCreate(sampler, "sampler", configMINIMAL_STACK_SIZE, nullptr, 1, nullptr);
	vTaskStartScheduler();
	for (;;)
	{
	}
}
