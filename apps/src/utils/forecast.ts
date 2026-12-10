import type { TimeSeriesPoint } from '@/types/forecast'

export const HOUR_MS = 3_600_000

/** Format a forecast timestamp in an explicit IANA time zone (DST-safe). */
export function formatForecastTime(
  value: string,
  timeZone: string,
  detail: 'time' | 'date' | 'full' = 'full',
): string {
  const date = new Date(value)
  if (!Number.isFinite(date.getTime())) return '—'
  return new Intl.DateTimeFormat('en-US', {
    timeZone,
    ...(detail !== 'time' ? ({ month: 'short', day: '2-digit' } as const) : {}),
    ...(detail !== 'date'
      ? ({ hour: '2-digit', minute: '2-digit', hourCycle: 'h23' } as const)
      : {}),
    ...(detail === 'full' ? ({ timeZoneName: 'shortOffset' } as const) : {}),
  }).format(date)
}

/** Chart-ready point: `predictedKw`/`actualKw` follow the chart's kW convention. */
export interface ForecastChartPoint {
  ts: string
  predictedKw: number | null
  actualKw: number | null
}

/** Window covered by a series: first and last timestamp, plus the average interval. */
export interface ForecastWindow {
  start: string
  end: string
  intervalMinutes: number
}

/**
 * Derive the covered window from the series itself.
 * Returns null when the series has fewer than two usable timestamps, because the
 * interval cannot be inferred and energy integration would be meaningless.
 */
export function forecastWindow(points: TimeSeriesPoint[]): ForecastWindow | null {
  const times = points
    .map((point) => Date.parse(point.ts))
    .filter((time) => Number.isFinite(time))
    .sort((a, b) => a - b)
  if (times.length < 2) return null
  const start = times[0]!
  const last = times[times.length - 1]!
  const interval = Math.round((last - start) / (times.length - 1))
  if (!Number.isFinite(interval) || interval <= 0) return null
  return {
    start: new Date(start).toISOString(),
    end: new Date(last + interval).toISOString(),
    intervalMinutes: interval / 60_000,
  }
}

/**
 * Hourly mean power integrated over complete, non-overlapping intervals.
 * Returns null for a gap, a duplicate, an invalid window or any missing reading.
 */
export function forecastEnergy(
  points: TimeSeriesPoint[],
  start: string,
  end: string,
  intervalMinutes = 60,
): number | null {
  const from = Date.parse(start)
  const to = Date.parse(end)
  const step = intervalMinutes * 60_000
  if (
    !Number.isFinite(from) ||
    !Number.isFinite(to) ||
    !Number.isFinite(step) ||
    step <= 0 ||
    to <= from
  )
    return null
  const count = (to - from) / step
  if (!Number.isInteger(count)) return null
  const window = points
    .filter((point) => Date.parse(point.ts) >= from && Date.parse(point.ts) < to)
    .slice()
    .sort((a, b) => Date.parse(a.ts) - Date.parse(b.ts))
  if (window.length !== count) return null
  let energy = 0
  for (let index = 0; index < count; index++) {
    const point = window[index]!
    if (
      Date.parse(point.ts) !== from + index * step ||
      point.predicted == null ||
      !Number.isFinite(point.predicted) ||
      point.predicted < 0
    )
      return null
    energy += (point.predicted * intervalMinutes) / 60
  }
  return energy
}
