import { describe, expect, it } from 'vitest'
import {
  createForecastPreview,
  forecastEnergy,
  formatForecastTime,
  HOUR_MS,
} from '../forecastPreview'

const sample = createForecastPreview(Date.parse('2026-11-09T12:37:00Z'))

describe('forecast preview data boundaries', () => {
  it('keeps future actuals absent and compares a batch generated before its target hours', () => {
    expect(sample.current.series.pv).toHaveLength(24)
    expect(sample.current.series.load.every((point) => point.actualKw === null)).toBe(true)
    expect(Date.parse(sample.current.end) - Date.parse(sample.current.start)).toBe(24 * HOUR_MS)
    expect(
      sample.previous.series.pv.every(
        (point) =>
          Date.parse(point.ts) >= Date.parse(sample.previous.generatedAt) &&
          Date.parse(point.ts) < Date.parse(sample.current.start),
      ),
    ).toBe(true)
    expect(sample.previous.series.pv.some((point) => point.actualKw === null)).toBe(true)
  })

  it('integrates mean power over intervals, preserves real zero and excludes the end boundary', () => {
    const points = sample.current.series.load.map((point) => ({ ...point, predictedKw: 2 }))
    points[0]!.predictedKw = 0
    points.push({ ts: sample.current.end, predictedKw: 999, actualKw: null })
    expect(forecastEnergy(points, sample.current.start, sample.current.end)).toBe(46)
  })

  it('does not publish energy totals for missing, duplicated or invalid hourly readings', () => {
    const points = sample.current.series.load
    expect(forecastEnergy(points.slice(1), sample.current.start, sample.current.end)).toBeNull()
    expect(
      forecastEnergy(
        [points[0]!, ...points.slice(0, -1)],
        sample.current.start,
        sample.current.end,
      ),
    ).toBeNull()
    for (const predictedKw of [null, NaN, Infinity, -1]) {
      expect(
        forecastEnergy(
          [{ ...points[0]!, predictedKw }, ...points.slice(1)],
          sample.current.start,
          sample.current.end,
        ),
      ).toBeNull()
    }
  })

  it('rejects invalid windows and supports a different explicit interval', () => {
    expect(forecastEnergy([], 'invalid', sample.current.end)).toBeNull()
    expect(forecastEnergy([], sample.current.end, sample.current.start)).toBeNull()
    expect(forecastEnergy([], sample.current.start, sample.current.end, 0)).toBeNull()
    expect(
      forecastEnergy(
        [{ ts: sample.current.start, predictedKw: 4, actualKw: null }],
        sample.current.start,
        new Date(Date.parse(sample.current.start) + HOUR_MS / 2).toISOString(),
        30,
      ),
    ).toBe(2)
  })

  it('distinguishes repeated local hours across daylight saving changes', () => {
    const before = formatForecastTime('2026-11-01T05:00:00Z', 'America/New_York')
    const after = formatForecastTime('2026-11-01T06:00:00Z', 'America/New_York')
    expect(before).toContain('01:00')
    expect(after).toContain('01:00')
    expect(before).toContain('GMT-4')
    expect(after).toContain('GMT-5')
    expect(formatForecastTime('invalid', 'America/New_York')).toBe('—')
  })
})
