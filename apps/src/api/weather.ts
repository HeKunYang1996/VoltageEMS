import { Request } from '@/utils/request'

export interface WeatherSummary {
  status: 'fresh' | 'stale' | 'unavailable'
  reason: 'not_configured' | 'unsupported_location' | 'upstream_unavailable' | 'no_forecast' | null
  source: 'NWS'
  shortForecast: string | null
  condition: string | null
  isDaytime: boolean | null
  periodStart: string | null
  periodEnd: string | null
  temperature: number | null
  temperatureUnit: 'F' | 'C' | null
  temperatureRange: {
    min: number
    max: number
    start: string
    end: string
  } | null
  windDirection: string | null
  windSpeed: string | null
  fetchedAt: string | null
}

export async function getWeather(signal?: AbortSignal): Promise<WeatherSummary> {
  const { data } = await Request.get<WeatherSummary>('/api/v1/weather', undefined, {
    showErrorMessage: false,
    skipGlobalLoading: true,
    signal,
  })
  return data
}
