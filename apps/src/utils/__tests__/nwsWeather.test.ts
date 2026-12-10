import { flushPromises, mount } from '@vue/test-utils'
import { defineComponent, h } from 'vue'
import { describe, expect, it, vi } from 'vitest'
import { type WeatherSummary } from '@/api/weather'
import { useNwsWeather } from '@/composables/useNwsWeather'
import { Request } from '@/utils/request'
import { formatNwsDisplay, UNAVAILABLE_WEATHER } from '@/utils/nwsWeather'
import partlyCloudyNight from '@/assets/icons/weather/partly-cloudy-night.svg'

vi.mock('@/utils/request', () => ({ Request: { get: vi.fn() } }))

const forecast: WeatherSummary = {
  status: 'fresh',
  reason: null,
  source: 'NWS',
  shortForecast: 'Partly Cloudy',
  condition: 'partly-cloudy',
  isDaytime: false,
  periodStart: '2026-12-03T04:00:00Z',
  periodEnd: '2026-12-03T05:00:00Z',
  temperature: 58,
  temperatureUnit: 'F',
  temperatureRange: {
    min: 54,
    max: 65,
    start: '2026-12-03T04:00:00Z',
    end: '2026-12-03T16:00:00Z',
  },
  windDirection: 'ESE',
  windSpeed: '5 mph',
  fetchedAt: '2026-12-03T04:05:00Z',
}

describe('edge weather', () => {
  it('loads the authenticated gateway endpoint when the header mounts', async () => {
    vi.mocked(Request.get).mockResolvedValueOnce({
      code: 200,
      message: 'success',
      success: true,
      data: forecast,
    })
    const wrapper = mount(
      defineComponent({
        setup() {
          const { display } = useNwsWeather()
          return () => h('div', { title: display.value.summary }, display.value.statusLabel)
        },
      }),
    )

    try {
      await flushPromises()

      expect(Request.get).toHaveBeenCalledWith('/api/v1/weather', undefined, {
        showErrorMessage: false,
        skipGlobalLoading: true,
        signal: expect.any(AbortSignal),
      })
      expect(wrapper.text()).toBe('Partly Cloudy')
      expect(wrapper.attributes('title')).toContain('ESE 5 mph')
    } finally {
      wrapper.unmount()
    }
  })

  it('renders a local night icon and the backend temperature range', () => {
    expect(formatNwsDisplay(forecast)).toEqual({
      statusLabel: 'Partly Cloudy',
      valueLabel: '54 ℉ / 65 ℉',
      summary: 'Partly Cloudy · ESE 5 mph · 54 ℉ / 65 ℉ · Data source: NOAA/NWS',
      iconSrc: partlyCloudyNight,
      isStale: false,
    })
  })

  it('marks a cached forecast and can display a single temperature', () => {
    const display = formatNwsDisplay({ ...forecast, status: 'stale', temperatureRange: null })
    expect(display.isStale).toBe(true)
    expect(display.valueLabel).toBe('58 ℉')
    expect(display.summary).toContain('Cached forecast · Last updated')
  })

  it('keeps an unavailable forecast local to the header', () => {
    const display = formatNwsDisplay({
      ...forecast,
      status: 'unavailable',
      reason: 'not_configured',
    })
    expect(display).toEqual({
      ...UNAVAILABLE_WEATHER,
      summary: 'Station location is not configured',
    })
  })

  it('preserves the forecast text for an unknown condition', () => {
    const display = formatNwsDisplay({ ...forecast, condition: 'new-condition' })
    expect(display.iconSrc).toBeUndefined()
    expect(display.statusLabel).toBe('Partly Cloudy')
  })
})
