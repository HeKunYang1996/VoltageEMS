import { describe, expect, it } from 'vitest'
import {
  resolveStatisticsRange,
  resolveStatisticsSources,
  buildProductionStatistics,
  pointReadings,
  HOUR,
  type EnergySource,
  type StatisticsPoint,
} from '../productionStatistics'
import type { BatchQueryResponse } from '@/types/Statistics/OverView'

const point: StatisticsPoint = {
  id: '2:14',
  instanceId: 2,
  device: 'Load A',
  name: 'Total Energy',
  pointId: '14',
  unit: 'kWh',
  factor: 1,
  color: '#fff',
}
const source: EnergySource = {
  id: '2:load',
  instanceId: 2,
  name: 'Load A',
  key: 'load',
  boundary: 'Load AC input',
  energy: point,
  daily: false,
}
const range = resolveStatisticsRange('day', '2026-11-08', '', null, 'UTC')!
function response(values: (number | null)[]): BatchQueryResponse[] {
  return [
    {
      redis_key: 'inst:2:M',
      point_id: '14',
      count: values.length,
      data: values.map((value, index) => ({
        timestamp: new Date(range.start + index * HOUR).toISOString(),
        value,
      })),
    },
  ]
}

describe('production statistics', () => {
  it('uses the supplied zone and handles 23/25-hour calendar days', () => {
    const spring = resolveStatisticsRange('day', '2026-03-08', '', null, 'America/New_York')!
    const fall = resolveStatisticsRange('day', '2026-11-01', '', null, 'America/New_York')!
    expect(spring.end - spring.start).toBe(23 * HOUR)
    expect(fall.end - fall.start).toBe(25 * HOUR)
    expect(resolveStatisticsRange('day', '2026-02-31', '', null)).toBeNull()
    expect(resolveStatisticsRange('custom', '', '', ['2026-01-01', '2026-04-04'])).toBeNull()
  })
  it('does not generate readings or convert missing values to zero', () => {
    const data = buildProductionStatistics([source], [], range, range.end)
    expect(data.totals.load.value).toBeNull()
    expect(data.totals.load.recorded).toBeNull()
    expect(data.status).toBe('No data')
    expect(data.coverage).toBe(0)
    expect(buildProductionStatistics([], [], range, range.end).coverage).toBeNull()
  })
  it('calculates a verified period from counter boundaries, preserving actual zero', () => {
    const data = buildProductionStatistics(
      [source],
      response(Array.from({ length: 25 }, (_, i) => (i < 2 ? 100 : 100 + (i - 1) * 10))),
      range,
      range.end,
    )
    expect(data.totals.load.value).toBe(230)
    expect(data.rows[0]!.cells.load.value).toBe(0)
    expect(data.status).toBe('Complete')
    expect(data.coverage).toBe(100)
  })
  it('keeps missing and reset intervals unknown while retaining the recorded subtotal', () => {
    const values: (number | null)[] = Array.from({ length: 25 }, (_, i) => i * 10)
    values[12] = null
    const data = buildProductionStatistics([source], response(values), range, range.end)
    expect(data.status).toBe('Partial')
    expect(data.totals.load.value).toBeNull()
    expect(data.totals.load.recorded).toBe(220)
    const reset = buildProductionStatistics([source], response([100, 110, 2, 12]), range, range.end)
    expect(reset.rows[1]!.cells.load.value).toBeNull()
    expect(reset.totals.load.recorded).toBe(20)
  })
  it('sums same-boundary devices but never aggregate samples or mixed boundaries', () => {
    const readings = response(Array.from({ length: 25 }, (_, i) => i * 10))
    expect(
      buildProductionStatistics([source], readings, range, range.end, true).totals.load.value,
    ).toBeNull()
    const second = { ...source, id: '3:load', instanceId: 3, energy: { ...point, instanceId: 3 } }
    const both = [...readings, { ...readings[0]!, redis_key: 'inst:3:M' }]
    const multiple = buildProductionStatistics([source, second], both, range, range.end)
    expect(multiple.totals.load.value).toBe(480)
    expect(multiple.sourceRows[0]!.total.value).toBe(240)
    // One device missing history makes every summed hour unknown rather than undercounted.
    const missing = buildProductionStatistics([source, second], readings, range, range.end)
    expect(missing.totals.load.value).toBeNull()
    const mixed = buildProductionStatistics(
      [source, { ...second, boundary: 'Other boundary' }],
      both,
      range,
      range.end,
    )
    expect(mixed.totals.load.value).toBeNull()
  })
  it('does not manufacture future hours or cross a daily counter reset', () => {
    const data = buildProductionStatistics(
      [source],
      response([100, 110, 120]),
      range,
      range.start + 2 * HOUR,
    )
    expect(data.hours).toHaveLength(2)
    expect(data.ongoing).toBe(true)
  })
  it('reads boundaries from collection-time samples that are not aligned to the hour', () => {
    // hissrv samples every 30 s at arbitrary offsets: …09:59:47, 10:00:17…
    const data = Array.from({ length: 24 * 120 + 1 }, (_, i) => ({
      timestamp: new Date(range.start - 13_000 + i * 30_000).toISOString(),
      value: i * 0.05,
    }))
    const result = buildProductionStatistics(
      [source],
      [{ redis_key: 'inst:2:M', point_id: '14', count: data.length, data }],
      range,
      range.end,
    )
    expect(result.status).toBe('Complete')
    expect(result.rows[0]!.cells.load.value).toBeCloseTo(6)
    // A boundary further than the tolerance from any sample stays unknown.
    const sparse = data.filter((sample) => {
      const ts = Date.parse(sample.timestamp)
      return ts <= range.start + HOUR - 10 * 60_000 || ts > range.start + HOUR
    })
    const gap = buildProductionStatistics(
      [source],
      [{ redis_key: 'inst:2:M', point_id: '14', count: sparse.length, data: sparse }],
      range,
      range.end,
    )
    expect(gap.rows[0]!.cells.load.value).toBeNull()
  })
  it('counts a daily counter across its midnight reset, but no other drop', () => {
    // Midnight is judged in the site zone, so the range must use it as well.
    const range = resolveStatisticsRange('day', '2026-11-08', '', null)!
    const at = (offset: number, value: number) => ({
      timestamp: new Date(range.start + offset).toISOString(),
      value,
    })
    const samples = [
      at(-20_000, 500),
      at(15_000, 0.2),
      at(HOUR - 10_000, 8),
      at(2 * HOUR - 5_000, 3),
      at(24 * HOUR - 20_000, 3),
    ]
    const readings = [{ redis_key: 'inst:2:M', point_id: '14', count: 5, data: samples }]
    const daily = buildProductionStatistics(
      [{ ...source, daily: true }],
      readings,
      range,
      range.end,
    )
    expect(daily.rows[0]!.cells.load.value).toBe(8)
    // 08:00 → 03:00 later in the day is a fault, not a reset.
    expect(daily.rows[1]!.cells.load.value).toBeNull()
    const total = buildProductionStatistics([source], readings, range, range.end)
    expect(total.rows[0]!.cells.load.value).toBeNull()
  })
  it('uses actual hourly readings instead of converting energy into pretend power', () => {
    const readings = [
      {
        redis_key: 'inst:2:M',
        point_id: '14',
        count: 2,
        data: [
          { timestamp: new Date(range.start + 10_000).toISOString(), value: 1 },
          { timestamp: new Date(range.start + 50_000).toISOString(), value: 3 },
        ],
      },
    ]
    expect(pointReadings(point, readings, [range.start, range.start + HOUR])).toEqual([3, null])
  })
  it('resolves actual saved sources, excludes generic and duplicate array-side metering', () => {
    const instances = [
      { instance_id: 2, instance_name: 'Load A', product_name: 'Meter' },
      { instance_id: 3, instance_name: 'Unassigned meter', product_name: 'Meter' },
      { instance_id: 6, instance_name: 'PV A', product_name: 'AC_Inverter' },
      { instance_id: 7, instance_name: 'Array A', product_name: 'PV_Group' },
    ]
    const products = {
      Meter: {
        product_name: 'Meter',
        measurements: [
          { measurement_id: 14, name: 'Total Energy', unit: 'kWh' },
          { measurement_id: 1, name: 'Total Active Power', unit: 'kW' },
        ],
      },
      AC_Inverter: {
        product_name: 'AC_Inverter',
        measurements: [
          { measurement_id: 17, name: 'Energy Today', unit: 'kWh' },
          { measurement_id: 1, name: 'Total Power', unit: 'kW' },
        ],
      },
    }
    const flow = {
      nodes: [
        { id: 'm', data: { instanceId: 2, productName: 'Meter' } },
        { id: 'l', data: { productName: 'Three_Phase_Load' } },
      ],
      edges: [{ source: 'm', target: 'l' }],
    }
    const result = resolveStatisticsSources(instances, products, flow)
    expect(result.sources.map((item) => item.id)).toEqual(['2:load', '6:pv'])
    expect(result.sources[1]!.energy?.pointId).toBe('17')
    expect(result.sources[1]!.daily).toBe(true)
    expect(
      result.points.every((item) =>
        instances.some((instance) => instance.instance_id === item.instanceId),
      ),
    ).toBe(true)
  })
})
