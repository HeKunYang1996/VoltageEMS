import type { BatchQueryResponse } from '@/types/Statistics/OverView'
import {
  pointReadings,
  STATISTICS_METRICS,
  type EnergySource,
  type StatisticsPoint,
} from './productionStatistics'

export function overviewPowerSeries(
  sources: EnergySource[],
  points: StatisticsPoint[],
  history: BatchQueryResponse[],
  hours: number[],
) {
  const seen = new Set<string>()
  return sources.flatMap((source) => {
    const point = points.find((point) => point.id === source.analysisId && point.unit === 'kW')
    if (!point || seen.has(point.id)) return []
    seen.add(point.id)
    const metric = STATISTICS_METRICS.find((metric) => metric.key === source.key)!
    const label =
      source.key === 'charge'
        ? 'Battery charge'
        : source.key === 'discharge'
          ? 'Battery discharge'
          : metric.short
    return [
      {
        name:
          label +
          (sources.filter((item) => item.key === source.key).length > 1 ? ' · ' + source.name : ''),
        data: pointReadings(point, history, hours),
        color: metric.color,
      },
    ]
  })
}
export function storageOperationSeries(
  soc: StatisticsPoint | undefined,
  points: StatisticsPoint[],
  history: BatchQueryResponse[],
  hours: number[],
) {
  if (!soc) return { lines: [], bars: [] }
  const lines = [{ name: 'SOC', data: pointReadings(soc, history, hours), color: '#69cbff' }]
  const bars = points
    .filter(
      (point) =>
        point.instanceId === soc.instanceId &&
        point.unit === 'kW' &&
        /^(Charge|Discharge) Power$/i.test(point.name),
    )
    .map((point) => ({
      name: /^Discharge/i.test(point.name) ? 'Discharge' : 'Charge',
      data: pointReadings(point, history, hours),
      color: /^Discharge/i.test(point.name) ? '#ff8733' : '#a78bfa',
    }))
  return { lines, bars }
}
