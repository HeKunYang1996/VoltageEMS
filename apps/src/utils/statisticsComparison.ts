import type { DeviceInstance, DeviceMeasurement, DeviceProduct } from '@/types/deviceCenter'
import type { StatisticsPoint } from './productionStatistics'

export const COMPARISON_GROUPS = [
  { id: 'power', label: 'Active power', unit: 'kW' },
  { id: 'energy', label: 'Energy', unit: 'kWh' },
  { id: 'voltage', label: 'Voltage', unit: 'V' },
  { id: 'current', label: 'Current', unit: 'A' },
  { id: 'temperature', label: 'Temperature', unit: '°C' },
  { id: 'frequency', label: 'Frequency', unit: 'Hz' },
  { id: 'soc', label: 'SOC', unit: '%' },
  { id: 'soh', label: 'SOH', unit: '%' },
  { id: 'efficiency', label: 'Efficiency', unit: '%' },
  { id: 'reactive', label: 'Reactive power', unit: 'kvar' },
  { id: 'apparent', label: 'Apparent power', unit: 'kVA' },
  { id: 'factor', label: 'Power factor', unit: '' },
] as const
export type ComparisonGroup = (typeof COMPARISON_GROUPS)[number]['id']
export type ComparisonUnit = (typeof COMPARISON_GROUPS)[number]['unit']
const colors = [
  '#69cbff',
  '#a78bfa',
  '#f6c85f',
  '#6dd400',
  '#ff8733',
  '#ee8bcb',
  '#4dd9c0',
  '#ff7878',
  '#a8c7fa',
  '#c8df74',
]
export function comparisonMeasurement(
  point: Pick<DeviceMeasurement, 'name' | 'unit'>,
): { group: ComparisonGroup; unit: ComparisonUnit; factor: number } | null {
  // "PV Voltage (Array)" means array-side voltage; battery "Cell Voltage Array"
  // is an array-valued channel rather than a plottable scalar.
  if (/\barray$/i.test(point.name)) return null
  const unit = (point.unit ?? '').trim().toLowerCase()
  const scales: Record<string, [ComparisonGroup, ComparisonUnit, number]> = {
    w: ['power', 'kW', 0.001],
    kw: ['power', 'kW', 1],
    mw: ['power', 'kW', 1000],
    wh: ['energy', 'kWh', 0.001],
    kwh: ['energy', 'kWh', 1],
    mwh: ['energy', 'kWh', 1000],
    v: ['voltage', 'V', 1],
    kv: ['voltage', 'V', 1000],
    a: ['current', 'A', 1],
    ma: ['current', 'A', 0.001],
    '℃': ['temperature', '°C', 1],
    '°c': ['temperature', '°C', 1],
    hz: ['frequency', 'Hz', 1],
    kvar: ['reactive', 'kvar', 1],
    var: ['reactive', 'kvar', 0.001],
    kva: ['apparent', 'kVA', 1],
    va: ['apparent', 'kVA', 0.001],
  }
  if (scales[unit]) {
    const [group, canonical, factor] = scales[unit]
    return { group, unit: canonical, factor }
  }
  if (point.name === 'Power Factor' && (!unit || unit === '1'))
    return { group: 'factor', unit: '', factor: 1 }
  if (unit === '%') {
    const group: ComparisonGroup | null = /\bSOC\b/i.test(point.name)
      ? 'soc'
      : /\bSOH\b/i.test(point.name)
        ? 'soh'
        : /efficiency/i.test(point.name)
          ? 'efficiency'
          : null
    if (group) return { group, unit: '%', factor: 1 }
  }
  return null
}
export function comparisonGroup(point: StatisticsPoint): ComparisonGroup | undefined {
  return comparisonMeasurement(point)?.group
}
export function buildComparisonPoints(
  instances: DeviceInstance[],
  products: Record<string, DeviceProduct>,
): StatisticsPoint[] {
  const points: StatisticsPoint[] = []
  for (const instance of instances)
    for (const measurement of products[instance.product_name]?.measurements ?? []) {
      const descriptor = comparisonMeasurement(measurement)
      if (!descriptor) continue
      const id = `${instance.instance_id}:${measurement.measurement_id}`
      if (points.some((point) => point.id === id)) continue
      points.push({
        id,
        instanceId: instance.instance_id,
        device: instance.instance_name,
        name: measurement.name,
        pointId: String(measurement.measurement_id),
        unit: descriptor.unit,
        factor: descriptor.factor,
        color: colors[points.length % colors.length]!,
      })
    }
  return points
}
