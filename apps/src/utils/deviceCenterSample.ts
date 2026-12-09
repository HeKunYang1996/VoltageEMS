import type {
  DeviceInstance,
  DeviceMetric,
  DeviceProduct,
  DeviceSnapshot,
} from '@/types/deviceCenter'
import type { HistoryDataPoint } from '@/types/Statistics/OverView'
import type { HistoryAlarmData } from '@/types/alarm'
import { sampleConnectionState } from '@/utils/homeDeviceHealth'

const HOUR = 3_600_000

/** Stable 0..1 pseudo-random number so sample values don't jump between renders. */
function seeded(a: number, b: number): number {
  const x = Math.sin(a * 127.1 + b * 311.7) * 43758.5453
  return x - Math.floor(x)
}

function sampleValue(name: string, unit: string, seed: number): number {
  const key = name.toLowerCase()
  const u = unit.toLowerCase()
  const between = (min: number, max: number, digits = 1) =>
    Number((min + (max - min) * seed).toFixed(digits))
  if (/status|state|direction|mode/.test(key)) return seed > 0.2 ? 1 : 0
  if (key.includes('soc')) return between(45, 92)
  if (key.includes('oil') || key.includes('fuel')) return between(55, 85)
  if (u === '%') return between(20, 95)
  if (u === 'kwh' || u === 'mwh') return between(80, 860)
  if (u === 'kw' || u === 'kvar' || u === 'kva') return between(2, 48)
  if (u === 'hz') return between(49.95, 50.05, 2)
  if (u === 'v') return key.includes('dc') ? between(560, 720) : between(228, 236)
  if (u === 'a') return between(8, 65)
  if (u.includes('°') || u === 'c' || key.includes('temp')) return between(28, 46)
  return between(0, 100)
}

const HISTORY_POINTS = 72

/** Sun-shaped 0..1 curve: zero before 06:00 and after 18:00, peak at noon. */
function daylight(timestamp: number): number {
  const date = new Date(timestamp)
  const hour = date.getHours() + date.getMinutes() / 60
  return hour <= 6 || hour >= 18 ? 0 : Math.sin(((hour - 6) / 12) * Math.PI)
}

/** Share of a day's solar energy produced by this time of day (0 at 06:00, 1 from 18:00). */
function harvested(timestamp: number): number {
  const date = new Date(timestamp)
  const hour = date.getHours() + date.getMinutes() / 60
  if (hour <= 6) return 0
  if (hour >= 18) return 1
  return (1 - Math.cos(((hour - 6) / 12) * Math.PI)) / 2
}

/**
 * Illustrative history ending at the metric's current value.
 * Energy accumulates, PV power follows daylight, other readings drift around the value.
 * A stale metric's line stops at its last sample time.
 */
export function sampleHistory(
  metric: DeviceMetric,
  start: number,
  end: number,
): HistoryDataPoint[] {
  const base = Number(metric.value.replace(/,/g, ''))
  if (!metric.available || !Number.isFinite(base)) return []
  const name = metric.name.toLowerCase()
  const unit = metric.unit.toLowerCase()
  const lastSample = Math.min(end, metric.timestamp ?? end)
  const isEnergy = unit === 'kwh' || unit === 'mwh' || unit === 'wh'
  // Grid frequency and voltage are tightly regulated; other readings drift more.
  const swing = unit === 'hz' ? 0.002 : unit === 'v' || unit === 'kv' ? 0.02 : 0.06
  const isSolar = (unit === 'kw' || unit === 'w') && /pv|solar/.test(name)
  const sunNow = daylight(lastSample)
  const solarPeak = sunNow > 0.15 ? base / sunNow : base
  const isDaily = isEnergy && name.includes('today')
  const harvestNow = harvested(lastSample)
  const dailyTotal = harvestNow > 0.05 ? base / harvestNow : base
  return Array.from({ length: HISTORY_POINTS }, (_, i) => {
    const t = start + (i * (end - start)) / (HISTORY_POINTS - 1)
    const noise = (seeded(metric.id, i) - 0.5) * swing
    let value: number
    // Daily counters reset at midnight; lifetime counters grow ~2% per day.
    if (isDaily) value = dailyTotal * harvested(t)
    else if (isEnergy) value = base * (1 - (0.02 * (lastSample - t)) / 86_400_000)
    else if (isSolar) value = solarPeak * daylight(t) * (1 + noise)
    else value = base * (1 + Math.sin(i / 7 + metric.id) * swing + noise)
    return {
      timestamp: new Date(t).toISOString(),
      value: t > lastSample ? null : Math.round(value * 100) / 100,
    }
  })
}

/**
 * Illustrative recovered alarm events on the device's own numeric readings,
 * newest first, spread over the two weeks before `now`.
 */
export function sampleAlarmHistory(
  instanceId: number,
  metrics: DeviceMetric[],
  now: number,
): HistoryAlarmData[] {
  const numeric = metrics.filter(
    (metric) =>
      metric.available && !metric.tone && Number.isFinite(Number(metric.value.replace(/,/g, ''))),
  )
  if (!numeric.length) return []
  return Array.from({ length: 12 }, (_, i) => {
    const metric = numeric[i % Math.min(numeric.length, 4)]!
    const value = Number(metric.value.replace(/,/g, ''))
    const high = i % 3 !== 1
    const level = [1, 2, 3][i % 3]!
    const threshold = Number((value * (high ? 0.95 : 1.05)).toFixed(1))
    const triggered = Math.floor(
      (now - (i + 1) * 26 * HOUR - seeded(instanceId, i) * 6 * HOUR) / 1000,
    )
    const duration = Math.round(120 + seeded(i, instanceId) * 3600)
    return {
      id: -(i + 1),
      rule_id: i % 4,
      rule_snapshot: {
        rule_name: `${metric.name} ${high ? 'high' : 'low'}`,
        warning_level: level,
        operator: high ? '>' : '<',
        value: String(threshold),
        description: '',
      },
      service_type: 'inst',
      channel_id: instanceId,
      data_type: 'M',
      point_id: metric.id,
      rule_name: `${metric.name} ${high ? 'high' : 'low'}`,
      warning_level: level,
      operator: high ? '>' : '<',
      threshold_value: threshold,
      trigger_value: Number((threshold * (high ? 1.02 : 0.98)).toFixed(1)),
      recovery_value: value,
      event_type: 'recovery',
      triggered_at: triggered,
      recovered_at: triggered + duration,
      duration,
      device_name: null,
      point_name: metric.name,
      unit: metric.unit || null,
    }
  })
}

/**
 * Illustrative snapshots and channel states for `?data=sample` / demo builds.
 * Device identity and point definitions stay real; only readings and states are generated.
 */
export function buildDeviceSample(
  devices: DeviceInstance[],
  products: Record<string, DeviceProduct>,
  now: number,
) {
  const snapshots: Record<number, DeviceSnapshot> = {}
  const pointStates: Record<number, boolean[]> = {}
  devices.forEach((device, index) => {
    const status = sampleConnectionState(index).status
    pointStates[device.instance_id] =
      status === 'connected' ? [true] : status === 'disconnected' ? [false] : [true, false]
    // A disconnected device keeps its last readings from a few hours ago.
    const sampledAt = status === 'disconnected' ? now - 3 * HOUR : now - 2000
    const values: Record<string, unknown> = {}
    const timestamps: Record<string, unknown> = {}
    for (const point of products[device.product_name]?.measurements ?? []) {
      const key = String(point.measurement_id)
      values[key] = sampleValue(
        point.name,
        point.unit ?? '',
        seeded(device.instance_id, point.measurement_id),
      )
      timestamps[key] = sampledAt
    }
    snapshots[device.instance_id] = { values, timestamps }
  })
  return { snapshots, pointStates }
}
