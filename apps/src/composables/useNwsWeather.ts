import { onMounted, onUnmounted, ref } from 'vue'
import { getWeather } from '@/api/weather'
import { formatNwsDisplay, UNAVAILABLE_WEATHER, type NwsWeatherDisplay } from '@/utils/nwsWeather'

const REFRESH_MS = 30 * 60 * 1000

export function useNwsWeather() {
  const display = ref<NwsWeatherDisplay>(UNAVAILABLE_WEATHER)
  let timer: ReturnType<typeof setInterval> | undefined
  let request: AbortController | undefined

  async function refresh() {
    if (request) return
    const controller = new AbortController()
    request = controller

    try {
      const weather = await getWeather(controller.signal)
      if (!controller.signal.aborted) display.value = formatNwsDisplay(weather)
    } catch {
      if (!controller.signal.aborted) display.value = UNAVAILABLE_WEATHER
    } finally {
      request = undefined
    }
  }

  onMounted(() => {
    void refresh()
    timer = setInterval(refresh, REFRESH_MS)
  })

  onUnmounted(() => {
    request?.abort()
    clearInterval(timer)
  })

  return { display }
}
