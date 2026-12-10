import { describe, it, expect } from 'vitest'
import { summarizeStatisticsAlarms, type StatisticsAlarmRecord } from '../statisticsAlarms'
import { overviewPowerSeries, storageOperationSeries } from '../statisticsOperations'
import { createStatisticsSample } from './fixtures/statisticsFixture'
import { resolveStatisticsRange, buildProductionStatistics } from '../productionStatistics'
const range = resolveStatisticsRange('day', '2026-11-10', '', null)!
const alarm: StatisticsAlarmRecord = {
  id: 1,
  rule_id: 1,
  service_type: 'inst',
  channel_id: 1,
  data_type: 'M',
  point_id: 1,
  rule_name: 'High voltage',
  warning_level: 2,
  triggered_at: range.start / 1000 + 100,
  device_name: 'Device A',
}
describe('three-row site analytics', () => {
  it('ranks devices by distinct alarm episode counts instead of rows or names', () => {
    const episodes = Array.from({ length: 7 }, (_, index) => ({
      ...alarm,
      id: index + 1,
      channel_id: index + 1,
      device_name: 'Same display name',
      rule_id: index + 1,
      warning_level: index === 2 ? 1 : 2,
    }))
    const repeated = { ...episodes[1]!, id: 20, triggered_at: alarm.triggered_at! + 200 }
    const summary = summarizeStatisticsAlarms(
      [repeated],
      [
        ...episodes,
        { ...repeated, id: 21, event_type: 'recovery', recovered_at: repeated.triggered_at! + 30 },
      ],
      range,
      range.end,
    )
    expect(summary.deviceTop5).toHaveLength(5)
    expect(summary.deviceTop5[0]).toMatchObject({ id: 2, total: 2 })
    expect(summary.deviceTop5[1]).toMatchObject({ id: 3, total: 1, critical: 1 })
    expect(summary.deviceTop5.filter((device) => device.id === 2)).toHaveLength(1)
    expect(summary.total).toBe(8)
  })
  it('keeps channel alarms unassigned instead of fabricating a device identity', () => {
    const summary = summarizeStatisticsAlarms(
      [{ ...alarm, service_type: 'com' }],
      [],
      range,
      range.end,
    )
    expect(summary.total).toBe(1)
    expect(summary.unassigned).toBe(1)
    expect(summary.deviceTop5).toEqual([])
  })
  it('compares declared primary powers and couples storage series to one physical device', () => {
    const sample = createStatisticsSample(range)
    const data = buildProductionStatistics(sample.sources, sample.series, range, range.end)
    const powers = overviewPowerSeries(sample.sources, sample.points, sample.series, data.hours)
    expect(powers).toHaveLength(5)
    expect(powers.every((series) => series.data.some((value) => value !== null))).toBe(true)
    const soc = sample.points.find((point) => point.name === 'SOC')!
    const storage = storageOperationSeries(soc, sample.points, sample.series, data.hours)
    expect(storage.lines.map((series) => series.name)).toEqual(['SOC'])
    expect(storage.bars.map((series) => series.name)).toEqual(['Charge', 'Discharge'])
    expect(storageOperationSeries(undefined, sample.points, sample.series, data.hours)).toEqual({
      lines: [],
      bars: [],
    })
    expect(
      overviewPowerSeries(sample.sources, sample.points, [], data.hours).every((series) =>
        series.data.every((value) => value === null),
      ),
    ).toBe(true)
  })
})
