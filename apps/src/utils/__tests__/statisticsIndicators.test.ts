import { describe, expect, it } from 'vitest'
import {
  buildProductionStatistics,
  HOUR,
  pointSampleSummary,
  resolveStatisticsRange,
  type StatisticsPoint,
} from '../productionStatistics'
import {
  buildDieselOperation,
  buildSocProfile,
  buildStatisticsIndicators,
  dailyGenerationTrend,
  dailySocRange,
  dailySourceEnergy,
  previousStatisticsRange,
  statisticsChange,
} from '../statisticsIndicators'
import { createStatisticsSample } from './fixtures/statisticsFixture'

describe('statistics indicators', () => {
  it('resolves the previous day, month and equal-length custom period', () => {
    const day = resolveStatisticsRange('day', '2026-03-01', '', null, 'UTC')!
    expect(previousStatisticsRange('day', day, 'UTC')!.startDate).toBe('2026-02-28')
    const month = resolveStatisticsRange('month', '', '2026-03', null, 'UTC')!
    const previousMonth = previousStatisticsRange('month', month, 'UTC')!
    expect([previousMonth.startDate, previousMonth.endDate]).toEqual(['2026-02-01', '2026-02-28'])
    const custom = resolveStatisticsRange('custom', '', '', ['2026-03-05', '2026-03-11'], 'UTC')!
    const previousCustom = previousStatisticsRange('custom', custom, 'UTC')!
    expect([previousCustom.startDate, previousCustom.endDate]).toEqual(['2026-02-26', '2026-03-04'])
  })
  it('reports change only against a known, positive baseline', () => {
    expect(statisticsChange(120, 100)).toBe(20)
    expect(statisticsChange(80, 100)).toBe(-20)
    expect(statisticsChange(10, 0)).toBeNull()
    expect(statisticsChange(null, 100)).toBeNull()
    expect(statisticsChange(10, undefined)).toBeNull()
  })
  it('derives off-grid indicators consistently with the energy totals', () => {
    const range = resolveStatisticsRange('day', '2026-11-10', '', null)!
    const sample = createStatisticsSample(range)
    const data = buildProductionStatistics(sample.sources, sample.series, range, range.end)
    const result = buildStatisticsIndicators(data, sample.ratings)
    const { pv, diesel, discharge } = data.totals
    expect(result.selfSufficiency).toBeCloseTo((pv.value! / (pv.value! + diesel.value!)) * 100)
    expect(result.equivalentCycles).toBeCloseTo(discharge.value! / 200)
    expect(buildStatisticsIndicators(data, {}).equivalentCycles).toBeNull()
  })
  it('treats a site without diesel as fully solar and hides unknown ratios', () => {
    const range = resolveStatisticsRange('day', '2026-11-10', '', null)!
    const sample = createStatisticsSample(range)
    const withoutDiesel = sample.sources.filter((source) => source.key !== 'diesel')
    const data = buildProductionStatistics(withoutDiesel, sample.series, range, range.end)
    expect(buildStatisticsIndicators(data, {}).selfSufficiency).toBe(100)
    expect(buildDieselOperation(data, {})).toBeNull()
    const empty = buildStatisticsIndicators(
      buildProductionStatistics(sample.sources, [], range, range.end),
      sample.ratings,
    )
    expect(empty.selfSufficiency).toBeNull()
  })
  it('summarises every sample with a gap-capped time-weighted average', () => {
    const point: StatisticsPoint = {
      id: '1:1',
      instanceId: 1,
      device: 'Meter',
      name: 'Voltage',
      pointId: '1',
      unit: 'V',
      factor: 1,
      color: '#fff',
    }
    const start = Date.UTC(2026, 10, 10)
    const at = (minutes: number, value: number | null) => ({
      timestamp: new Date(start + minutes * 60_000).toISOString(),
      value,
    })
    const series = [
      {
        redis_key: 'inst:1:M',
        point_id: '1',
        count: 4,
        // 10 V held 15 min, 40 V held 45 min, then a 3-hour gap capped to 1 hour of 20 V.
        data: [at(0, 10), at(15, 40), at(60, 20), at(240, 30), at(250, null)],
      },
    ]
    const summary = pointSampleSummary(point, series, start, start + 6 * HOUR)
    expect(summary).toMatchObject({
      minimum: 10,
      minimumTime: start,
      maximum: 40,
      maximumTime: start + 15 * 60_000,
    })
    expect(summary.average).toBeCloseTo((10 * 15 + 40 * 45 + 20 * 60) / 120)
    expect(pointSampleSummary(point, [], start, start + HOUR).average).toBeNull()
  })
  it('bins generator running hours by load rate and estimates fuel from ratings', () => {
    const range = resolveStatisticsRange('day', '2026-11-10', '', null)!
    const sample = createStatisticsSample(range)
    const data = buildProductionStatistics(sample.sources, sample.series, range, range.end)
    const result = buildDieselOperation(data, sample.ratings)!
    expect(result.runtime).toBeGreaterThan(0)
    expect(result.bands!.reduce((sum, value) => sum + value, 0)).toBe(result.runtime)
    expect(result.fuel).toBeCloseTo(data.totals.diesel.value! * 0.28)
    expect(result.averageRate).toBeGreaterThan(0)
    const unrated = buildDieselOperation(data, {})!
    expect(unrated.runtime).toBe(result.runtime)
    expect([unrated.bands, unrated.averageRate, unrated.fuel]).toEqual([null, null, null])
  })
  it('profiles SOC bands and daily ranges from the selected battery', () => {
    const range = resolveStatisticsRange('custom', '', '', ['2026-11-09', '2026-11-11'])!
    const sample = createStatisticsSample(range)
    const data = buildProductionStatistics(sample.sources, sample.series, range, range.end)
    const soc = sample.points.find((point) => point.name === 'SOC')!
    const profile = buildSocProfile(soc, sample.series, data.hours, range.start, range.end)
    expect(profile.recorded).toBe(72)
    expect(profile.bands.reduce((sum, value) => sum + value, 0)).toBe(72)
    expect(profile.minimum).toBeLessThanOrEqual(profile.average!)
    const dates = data.rows.map((row) => row.date)
    expect(dates).toHaveLength(3)
    const daily = dailySocRange(soc, sample.series, dates, range.start, range.end)
    daily.min.forEach((min, index) => expect(min!).toBeLessThan(daily.max[index]!))
    const charge = sample.sources.find((source) => source.key === 'charge')!
    const energy = dailySourceEnergy(data, charge.id, dates)
    expect(energy.reduce((sum, value) => sum! + value!, 0)).toBeCloseTo(data.totals.charge.value!)
    const trend = dailyGenerationTrend(data)
    trend.forEach((day) =>
      expect(day.selfSufficiency).toBeCloseTo((day.pv! / (day.pv! + day.diesel!)) * 100),
    )
  })
})
