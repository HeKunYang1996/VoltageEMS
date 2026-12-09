import dayjs from 'dayjs'
import type { BatchQueryResponse } from '@/types/Statistics/OverView'
import {
  HOUR,
  STATISTICS_ZONE,
  type EnergyKey,
  type EnergySource,
  type StatisticsPoint,
  type StatisticsRange,
} from './productionStatistics'
import type { StatisticsAlarmRecord } from './statisticsAlarms'
import type { DeviceRatingMap } from './statisticsIndicators'

/** Explicit development-only sample dataset, separate from station records and API failures. */
export function createStatisticsSample(range: StatisticsRange) {
  const points: StatisticsPoint[] = [
    {
      id: 'sample-pv',
      instanceId: 9001,
      device: 'PV inverter 01',
      name: 'Total Power',
      pointId: '1',
      unit: 'kW',
      factor: 1,
      color: '#69cbff',
    },
    {
      id: 'sample-load',
      instanceId: 9004,
      device: 'Load meter 01',
      name: 'Total Active Power',
      pointId: '1',
      unit: 'kW',
      factor: 1,
      color: '#6dd400',
    },
    {
      id: 'sample-diesel',
      instanceId: 9003,
      device: 'Generator 01',
      name: 'Diesel Power',
      pointId: '1',
      unit: 'kW',
      factor: 1,
      color: '#f6c85f',
    },
    {
      id: 'sample-charge',
      instanceId: 9002,
      device: 'Battery 01',
      name: 'Charge Power',
      pointId: '5',
      unit: 'kW',
      factor: 1,
      color: '#a78bfa',
    },
    {
      id: 'sample-discharge',
      instanceId: 9002,
      device: 'Battery 01',
      name: 'Discharge Power',
      pointId: '6',
      unit: 'kW',
      factor: 1,
      color: '#ff8733',
    },
    {
      id: 'sample-soc',
      instanceId: 9002,
      device: 'Battery 01',
      name: 'SOC',
      pointId: '7',
      unit: '%',
      factor: 1,
      color: '#69cbff',
    },
  ]
  const keys: EnergyKey[] = ['pv', 'load', 'diesel', 'charge', 'discharge']
  const sources: EnergySource[] = keys.map((key, index) => {
    const power = points[index]!
    return {
      id: 'sample-' + key + '-energy',
      instanceId: power.instanceId,
      name: power.device,
      key,
      daily: false,
      boundary:
        key === 'charge' || key === 'discharge'
          ? key === 'charge'
            ? 'Storage AC input'
            : 'Storage AC output'
          : key === 'pv'
            ? 'PV AC output'
            : key === 'load'
              ? 'Load AC input'
              : 'Generator AC output',
      analysisId: power.id,
      energy: {
        ...power,
        id: power.id + '-energy',
        pointId: String(100 + index),
        name: 'Total Energy',
        unit: 'kWh',
      },
    }
  })
  const extraDescriptors: [number, string, StatisticsPoint['unit'], number, number][] = [
    [0, 'DC Power', 'kW', 30, 24],
    [0, 'Power A', 'kW', 10, 8],
    [0, 'Power B', 'kW', 10.5, 8],
    [0, 'Power C', 'kW', 9.8, 8],
    [0, 'DC Voltage', 'V', 650, 45],
    [0, 'Voltage A', 'V', 230, 3],
    [1, 'A Phase Voltage', 'V', 231, 4],
    [5, 'Total Voltage', 'V', 52, 1.2],
    [0, 'DC Current', 'A', 40, 25],
    [1, 'A Phase Current', 'A', 45, 15],
    [5, 'Total Current', 'A', 5, 35],
    [0, 'Temperature', '°C', 38, 9],
    [5, 'Max Battery Pack Temperature', '°C', 30, 5],
    [2, 'Diesel Temperature', '°C', 65, 12],
    [0, 'AC Frequency', 'Hz', 60, 0.12],
    [1, 'Frequency', 'Hz', 60, 0.08],
    [2, 'Frequency', 'Hz', 60, 0.15],
    [5, 'SOH', '%', 97.5, 0.1],
    [0, 'Efficiency', '%', 96, 1.3],
    [1, 'Total Reactive Power', 'kvar', 8, 3],
    [1, 'Power Factor', '', 0.97, 0.02],
  ]
  const extras = extraDescriptors.map(([deviceIndex, name, unit], index) => ({
    ...points[deviceIndex]!,
    id: 'sample-extra-' + index,
    pointId: String(200 + index),
    name,
    unit,
    color: ['#69cbff', '#a78bfa', '#f6c85f', '#6dd400', '#ff8733', '#ee8bcb'][index % 6]!,
  }))
  points.push(...extras, ...sources.map((source) => source.energy!))
  const series: BatchQueryResponse[] = points.map((point) => ({
    redis_key: `inst:${point.instanceId}:M`,
    point_id: point.pointId,
    count: 0,
    data: [],
  }))
  const add = (point: StatisticsPoint, ts: number, value: number) => {
    const target = series.find(
      (item) => item.redis_key === `inst:${point.instanceId}:M` && item.point_id === point.pointId,
    )!
    target.data.push({
      timestamp: new Date(ts).toISOString(),
      value: Math.round(value * 100) / 100,
    })
    target.count++
  }
  const totals: Record<EnergyKey, number> = {
    pv: 12000,
    diesel: 8000,
    load: 18000,
    charge: 3000,
    discharge: 2800,
  }
  for (let ts = range.start; ts < range.end; ts += HOUR) {
    const local = dayjs(ts).tz(STATISTICS_ZONE),
      hour = local.hour()
    const weather = 0.85 + (local.date() % 5) * 0.035
    const demand = 0.94 + (local.date() % 7) * 0.02
    const pvAt = (h: number) =>
      Math.max(0, Math.sin(((h - 6) / 12) * Math.PI)) * 64 * weather * (h >= 6 && h < 18 ? 1 : 0)
    const loadAt = (h: number) =>
      (24 + 11 * Math.exp(-((h - 10) ** 2) / 14) + 22 * Math.exp(-((h - 19) ** 2) / 10)) * demand
    const pv = pvAt(hour)
    const load = loadAt(hour)
    const charge = Math.max(0, pv - load)
    const dailyCharge = Array.from({ length: 24 }, (_, h) => Math.max(0, pvAt(h) - loadAt(h)))
    const dischargePerHour = dailyCharge.reduce((sum, value) => sum + value, 0) / 5
    const discharge = hour >= 18 && hour < 23 ? dischargePerHour : 0
    const soc = Math.min(
      98,
      48 +
        (dailyCharge.slice(0, hour).reduce((sum, value) => sum + value, 0) -
          dischargePerHour * Math.max(0, Math.min(5, hour - 18))) /
          3,
    )
    const values: Record<EnergyKey, number> = {
      pv,
      load,
      charge,
      discharge,
      diesel: Math.max(0, load + charge - pv - discharge),
    }
    sources.forEach((source) => {
      add(source.energy!, ts, totals[source.key])
      totals[source.key] += values[source.key]
    })
    keys.forEach((key, index) => {
      add(points[index]!, ts, values[key] * 0.96)
      add(points[index]!, ts + 35 * 60_000, values[key] * 1.04)
    })
    add(points[5]!, ts, soc)
    extras.forEach((point, index) => {
      const [, , , base, amplitude] = extraDescriptors[index]!
      const value = base + amplitude * Math.sin(((hour - 6) / 24) * Math.PI * 2 + index * 0.15)
      add(point, ts, value)
      add(point, ts + 35 * 60_000, value + amplitude * 0.03)
    })
  }
  sources.forEach((source) => add(source.energy!, range.end, totals[source.key]))
  add(points[5]!, range.end, 48)
  const ratings: DeviceRatingMap = {
    9002: { capacity: 200 },
    9003: { maxPower: 60, fuelRate: 0.28 },
  }
  return { points, sources, series, ratings }
}
export function createStatisticsSampleAlarms(range: StatisticsRange) {
  const active: StatisticsAlarmRecord[] = [],
    events: StatisticsAlarmRecord[] = []
  const patterns = [
    {
      name: 'Battery temperature high',
      device: 'Battery 01',
      channel: 9002,
      level: 2,
      hour: 11,
      duration: 1200,
    },
    {
      name: 'Inverter output voltage high',
      device: 'PV inverter 01',
      channel: 9001,
      level: 1,
      hour: 13,
      duration: 420,
    },
    {
      name: 'Communication interrupted',
      device: 'Load meter 01',
      channel: 9004,
      level: 2,
      hour: 16,
      duration: 180,
    },
    {
      name: 'Battery SOC low',
      device: 'Battery 01',
      channel: 9002,
      level: 3,
      hour: 21,
      duration: 1800,
    },
  ]
  patterns.push(
    {
      name: 'Generator coolant temperature high',
      device: 'Generator 01',
      channel: 9003,
      level: 1,
      hour: 10,
      duration: 900,
    },
    {
      name: 'Converter temperature high',
      device: 'PCS 01',
      channel: 9007,
      level: 2,
      hour: 15,
      duration: 600,
    },
    {
      name: 'Inverter output voltage low',
      device: 'PV inverter 02',
      channel: 9005,
      level: 2,
      hour: 14,
      duration: 360,
    },
    {
      name: 'Meter communication interrupted',
      device: 'Load meter 02',
      channel: 9006,
      level: 2,
      hour: 17,
      duration: 240,
    },
  )
  let id = 1
  for (let ts = range.start, day = 0; ts < range.end; ts += 24 * HOUR, day++) {
    patterns.forEach((pattern, index) => {
      if ((day + index) % 3 === 2) return
      const at = Math.min(ts + pattern.hour * HOUR + 12 * 60_000, range.end - 60_000)
      if (at < range.start || at >= range.end) return
      const row: StatisticsAlarmRecord = {
        id: id++,
        rule_id: index + 1,
        service_type: 'inst',
        channel_id: pattern.channel,
        data_type: 'M',
        point_id: index + 1,
        rule_name: pattern.name,
        warning_level: pattern.level,
        triggered_at: Math.floor(at / 1000),
        device_name: pattern.device,
      }
      if (ts + 24 * HOUR >= range.end && index === 0) active.push(row)
      else
        events.push({
          ...row,
          event_type: 'recovery',
          recovered_at: Math.min(
            row.triggered_at! + pattern.duration,
            Math.floor(range.end / 1000) - 1,
          ),
        })
    })
  }
  return { active, events }
}
