import type { WeatherSummary } from '@/api/weather'
import { resolveNwsWeatherIcon } from '@/utils/nwsWeatherIcons'

export interface NwsWeatherDisplay {
  statusLabel: string
  valueLabel: string
  summary: string
  iconSrc?: string
  isStale?: boolean
}

export const UNAVAILABLE_WEATHER: NwsWeatherDisplay = {
  statusLabel: '—',
  valueLabel: '—',
  summary: 'Weather unavailable',
}

const REASON_LABELS: Record<NonNullable<WeatherSummary['reason']>, string> = {
  not_configured: 'Station location is not configured',
  unsupported_location: 'Station is outside the NWS forecast area',
  upstream_unavailable: 'Weather service is temporarily unavailable',
  no_forecast: 'No forecast is available for this station',
}

function formatTemperature(weather: WeatherSummary): string {
  if (!weather.temperatureUnit) return '—'
  const unit = weather.temperatureUnit === 'C' ? '℃' : '℉'
  const range = weather.temperatureRange
  if (range) {
    return range.min === range.max
      ? `${range.min} ${unit}`
      : `${range.min} ${unit} / ${range.max} ${unit}`
  }
  return weather.temperature == null ? '—' : `${weather.temperature} ${unit}`
}

export function formatNwsDisplay(weather: WeatherSummary): NwsWeatherDisplay {
  if (weather.status === 'unavailable') {
    return {
      ...UNAVAILABLE_WEATHER,
      summary: (weather.reason && REASON_LABELS[weather.reason]) || UNAVAILABLE_WEATHER.summary,
    }
  }

  const shortForecast = weather.shortForecast?.trim()
  const wind = [weather.windDirection, weather.windSpeed].filter(Boolean).join(' ')
  const valueLabel = formatTemperature(weather)
  const isStale = weather.status === 'stale'
  const updateTime = weather.fetchedAt && new Date(weather.fetchedAt)
  const staleLabel =
    isStale &&
    (updateTime && Number.isFinite(updateTime.getTime())
      ? `Cached forecast · Last updated ${updateTime.toLocaleString()}`
      : 'Cached forecast')

  return {
    statusLabel: shortForecast || '—',
    valueLabel,
    summary: [
      shortForecast,
      wind,
      valueLabel !== '—' && valueLabel,
      staleLabel,
      'Data source: NOAA/NWS',
    ]
      .filter(Boolean)
      .join(' · '),
    iconSrc: resolveNwsWeatherIcon(weather.condition, weather.isDaytime),
    isStale,
  }
}
