import { describe, it, expect } from 'vitest'
import { summarizeStatisticsAlarms, type StatisticsAlarmRecord } from '../statisticsAlarms'
import {
  pointHourlyPeaks,
  statisticsPeak,
  HOUR,
  type StatisticsPoint,
} from '../productionStatistics'

const range = {
  start: Date.parse('2026-11-08T00:00:00Z'),
  end: Date.parse('2026-11-09T00:00:00Z'),
  startDate: '2026-11-08',
  endDate: '2026-11-08',
}
const alarm: StatisticsAlarmRecord = {
  id: 1,
  rule_id: 8,
  service_type: 'inst',
  channel_id: 2,
  data_type: 'M',
  point_id: 5,
  rule_name: 'Battery temperature',
  warning_level: 1,
  triggered_at: range.start / 1000 + 10,
  device_name: 'Battery',
}
const point: StatisticsPoint = {
  id: '2:5',
  instanceId: 2,
  device: 'Battery',
  name: 'Charge Power',
  pointId: '5',
  unit: 'kW',
  factor: 0.001,
  color: '#fff',
}
describe('report alarm episodes', () => {
  it('counts an episode once across trigger and recovery events and an older active snapshot', () => {
    const recovery = {
      ...alarm,
      id: 3,
      event_type: 'recovery',
      recovered_at: range.start / 1000 + 100,
    }
    const result = summarizeStatisticsAlarms(
      [alarm],
      [{ ...alarm, id: 2, event_type: 'trigger' }, recovery],
      range,
      range.end,
    )
    expect(result.total).toBe(1)
    expect(result.critical).toBe(1)
    expect(result.recovered).toBe(1)
    expect(result.activeNow).toBe(0)
    expect(result.levels[0]!.value).toBe(1)
  })
  it('includes recovery-only history and separately repeated alarm episodes', () => {
    const result = summarizeStatisticsAlarms(
      [{ ...alarm, triggered_at: alarm.triggered_at! + 500 }],
      [{ ...alarm, event_type: 'recovery', recovered_at: alarm.triggered_at! + 100 }],
      range,
      range.end,
    )
    expect(result.total).toBe(2)
    expect(result.activeNow).toBe(1)
  })
  it('uses an end-exclusive window and does not label recoveries after the period as in-period', () => {
    const result = summarizeStatisticsAlarms(
      [{ ...alarm, triggered_at: range.end / 1000 }],
      [
        { ...alarm, recovered_at: range.end / 1000 + 100 },
        { ...alarm, id: 2, triggered_at: range.start / 1000 - 1 },
        { ...alarm, id: 3, triggered_at: null },
      ],
      range,
      range.end,
    )
    expect(result.total).toBe(1)
    expect(result.recovered).toBe(0)
    expect(result.activeNow).toBe(0)
  })
  it('keeps real zero and unknown levels distinct', () => {
    expect(summarizeStatisticsAlarms([], [], range, range.end).total).toBe(0)
    const result = summarizeStatisticsAlarms([{ ...alarm, warning_level: 9 }], [], range, range.end)
    expect(result.levels.find((level) => level.name === 'Other')!.value).toBe(1)
  })
})
describe('recorded curve peaks', () => {
  it('retains an intrahour maximum and its actual time instead of the last reading', () => {
    const peakTime = range.start + 12 * 60_000 + 45_000
    const samples = [
      { timestamp: new Date(peakTime).toISOString(), value: 9000 },
      { timestamp: new Date(range.start + 59 * 60_000).toISOString(), value: 1000 },
      { timestamp: new Date(range.start + HOUR).toISOString(), value: null },
    ]
    const result = pointHourlyPeaks(
      point,
      [{ redis_key: 'inst:2:M', point_id: '5', count: samples.length, data: samples }],
      [range.start, range.start + HOUR],
    )
    expect(result.values).toEqual([9, null])
    expect(result.times).toEqual([peakTime, null])
    expect(statisticsPeak(result.values)).toEqual({ index: 0, value: 9 })
  })
  it('handles zero, negative readings, missing values and ties', () => {
    expect(statisticsPeak([null, NaN])).toBeNull()
    expect(statisticsPeak([null, 0, -1])).toEqual({ index: 1, value: 0 })
    expect(statisticsPeak([-5, -1, -1])).toEqual({ index: 1, value: -1 })
  })
})
