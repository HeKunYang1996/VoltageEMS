import { describe, expect, it } from 'vitest'
import {
  forecastEnergy,
  forecastWindow,
  formatForecastTime,
  HOUR_MS,
  type ForecastChartPoint,
} from '../forecast'
import type { TimeSeriesPoint } from '@/types/forecast'

const point = (ts: string, predicted: number, actual: number | null = null): TimeSeriesPoint => ({
  ts,
  predicted,
  actual,
  p10: null,
  p50: null,
  p90: null,
  weather: null,
})

const START = Date.parse('2026-11-09T12:00:00Z')
const hourly = Array.from({ length: 24 }, (_, index) =>
  point(new Date(START + index * HOUR_MS).toISOString(), 2),
)

describe('forecast window derived from the API series', () => {
  it('takes the first and last timestamp and infers the interval', () => {
    expect(forecastWindow(hourly)).toEqual({
      start: new Date(START).toISOString(),
      end: new Date(START + 24 * HOUR_MS).toISOString(),
      intervalMinutes: 60,
    })
  })

  it('returns null when the interval cannot be inferred', () => {
    expect(forecastWindow([])).toBeNull()
    expect(forecastWindow([hourly[0]!])).toBeNull()
    expect(forecastWindow([hourly[0]!, point('invalid', 1)])).toBeNull()
    expect(forecastWindow([hourly[0]!, hourly[0]!])).toBeNull()
  })
})

describe('forecastEnergy', () => {
  const window = forecastWindow(hourly)!

  it('integrates mean power over full intervals and excludes the end boundary', () => {
    const points = hourly.map((item) => ({ ...item, predicted: 2 }))
    points[0]!.predicted = 0
    points.push(point(window.end, 999))
    expect(forecastEnergy(points, window.start, window.end)).toBe(46)
  })

  it('does not publish totals for missing, duplicated or invalid readings', () => {
    expect(forecastEnergy(hourly.slice(1), window.start, window.end)).toBeNull()
    expect(forecastEnergy([hourly[0]!, ...hourly.slice(0, -1)], window.start, window.end)).toBeNull()
    for (const predicted of [Number.NaN, Number.POSITIVE_INFINITY, -1]) {
      expect(
        forecastEnergy(
          [{ ...hourly[0]!, predicted }, ...hourly.slice(1)],
          window.start,
          window.end,
        ),
      ).toBeNull()
    }
  })

  it('rejects invalid windows and supports a different explicit interval', () => {
    expect(forecastEnergy([], 'invalid', window.end)).toBeNull()
    expect(forecastEnergy([], window.end, window.start)).toBeNull()
    expect(forecastEnergy([], window.start, window.end, 0)).toBeNull()
    expect(
      forecastEnergy(
        [point(window.start, 4)],
        window.start,
        new Date(START + HOUR_MS / 2).toISOString(),
        30,
      ),
    ).toBe(2)
  })
})

describe('formatForecastTime', () => {
  it('formats in the requested zone and survives repeated DST hours', () => {
    const before = formatForecastTime('2026-11-01T05:00:00Z', 'America/New_York')
    const after = formatForecastTime('2026-11-01T06:00:00Z', 'America/New_York')
    expect(before).toContain('01:00')
    expect(after).toContain('01:00')
    expect(before).toContain('GMT-4')
    expect(after).toContain('GMT-5')
    expect(formatForecastTime('invalid', 'America/New_York')).toBe('—')
  })

  it('can omit the date or the time on request', () => {
    const value = '2026-11-09T12:34:00Z'
    expect(formatForecastTime(value, 'UTC', 'time')).toBe('12:34')
    expect(formatForecastTime(value, 'UTC', 'date')).toBe('Nov 09')
  })
})

describe('ForecastChartPoint', () => {
  it('maps forecast/actual values to the chart kW fields', () => {
    const mapped: ForecastChartPoint = {
      ts: hourly[0]!.ts,
      predictedKw: hourly[0]!.predicted,
      actualKw: hourly[0]!.actual,
    }
    expect(mapped).toEqual({ ts: hourly[0]!.ts, predictedKw: 2, actualKw: null })
  })
})
