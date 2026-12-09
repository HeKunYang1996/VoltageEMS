import { describe, expect, it } from 'vitest'
import { createStatisticsSample, createStatisticsSampleAlarms } from '../statisticsSample'
import {
  buildProductionStatistics,
  resolveStatisticsRange,
  pointHourlyPeaks,
  statisticsPeak,
} from '../productionStatistics'
import { summarizeStatisticsAlarms } from '../statisticsAlarms'

describe('explicit statistics sample data', () => {
  it('reconciles hourly energy, period totals and generation/load/storage balance', () => {
    const range = resolveStatisticsRange('day', '2026-11-10', '', null)!
    const sample = createStatisticsSample(range)
    const data = buildProductionStatistics(sample.sources, sample.series, range, range.end)
    expect(data.status).toBe('Complete')
    expect(data.totals.pv.value).toBeGreaterThan(0)
    for (const row of data.rows) {
      const c = row.cells
      expect(c.pv.value! + c.diesel.value! + c.discharge.value!).toBeCloseTo(
        c.load.value! + c.charge.value!,
        1,
      )
    }
    const peaks = pointHourlyPeaks(sample.points[0]!, sample.series, data.hours)
    expect(statisticsPeak(peaks.values)!.value).toBeGreaterThan(40)
  })
  it('provides monthly and longest custom data without pretending history was truncated', () => {
    for (const range of [
      resolveStatisticsRange('month', '', '2026-10', null)!,
      resolveStatisticsRange('custom', '', '', ['2026-01-01', '2026-04-03'])!,
    ]) {
      const sample = createStatisticsSample(range)
      expect(sample.series.every((series) => series.count < 5000)).toBe(true)
      expect(
        buildProductionStatistics(sample.sources, sample.series, range, range.end).limited,
      ).toBe(false)
    }
  })
  it('includes multiple alarm levels and both active and recovered episodes', () => {
    const range = resolveStatisticsRange('day', '2026-11-10', '', null)!
    const sample = createStatisticsSampleAlarms(range)
    const summary = summarizeStatisticsAlarms(sample.active, sample.events, range, range.end)
    expect(summary.total).toBeGreaterThan(1)
    expect(summary.critical).toBeGreaterThan(0)
    expect(summary.activeNow).toBe(1)
    expect(summary.recovered).toBeGreaterThan(0)
  })
})
