import dayjs from 'dayjs'
import utc from 'dayjs/plugin/utc'
import timezone from 'dayjs/plugin/timezone'
import type { DeviceInstance, DeviceProduct, DeviceTopologyFlow } from '@/types/deviceCenter'
import type { BatchQueryResponse } from '@/types/Statistics/OverView'
import { deviceKind } from '@/utils/deviceCenter'
import { buildComparisonPoints, type ComparisonUnit } from './statisticsComparison'

dayjs.extend(utc)
dayjs.extend(timezone)

export const STATISTICS_ZONE = Intl.DateTimeFormat().resolvedOptions().timeZone
export const HOUR = 3_600_000
export const HISTORY_LIMIT = 5000
export const ENERGY_KEYS = ['pv', 'diesel', 'load', 'charge', 'discharge'] as const
export type EnergyKey = (typeof ENERGY_KEYS)[number]
export type ReportPeriod = 'day' | 'month' | 'custom'
export interface StatisticsRange {
  start: number
  end: number
  startDate: string
  endDate: string
}
export const STATISTICS_METRICS = [
  { key: 'pv', label: 'PV generation', short: 'PV', color: '#69cbff' },
  { key: 'diesel', label: 'Diesel generator energy', short: 'DG', color: '#f6c85f' },
  { key: 'load', label: 'Load consumption', short: 'Load', color: '#6dd400' },
  { key: 'charge', label: 'Storage charge', short: 'Charge', color: '#a78bfa' },
  { key: 'discharge', label: 'Storage discharge', short: 'Discharge', color: '#ff8733' },
] as const
export interface StatisticsPoint {
  id: string
  instanceId: number
  device: string
  name: string
  pointId: string
  unit: ComparisonUnit
  factor: number
  color: string
}
export interface EnergySource {
  id: string
  instanceId: number
  name: string
  key: EnergyKey
  boundary: string
  energy?: StatisticsPoint
  analysisId?: string
  daily: boolean
}
export function statisticsDate(timestamp: number, zone = STATISTICS_ZONE) {
  return dayjs(timestamp).tz(zone).format('YYYY-MM-DD')
}
export function statisticsTime(timestamp: number, full = false, zone = STATISTICS_ZONE) {
  return dayjs(timestamp)
    .tz(zone)
    .format(full ? 'MMM DD, HH:mm [UTC]Z' : 'HH:mm')
}
export function statisticsTooltipTime(timestamp: number) {
  return dayjs(timestamp).tz(STATISTICS_ZONE).format('YYYY-MM-DD HH:mm')
}
export function statisticsPeakTime(timestamp: number) {
  return dayjs(timestamp).tz(STATISTICS_ZONE).format('MMM DD, HH:mm:ss [UTC]Z')
}
export function statisticsNumber(value: number | null | undefined, digits = 2) {
  return value == null || !Number.isFinite(value)
    ? '—'
    : value.toLocaleString('en-US', {
        minimumFractionDigits: 0,
        maximumFractionDigits: Math.min(2, Math.max(0, digits)),
      })
}
export function resolveStatisticsRange(
  period: ReportPeriod,
  day: string,
  month: string,
  custom: string[] | null,
  zone = STATISTICS_ZONE,
): StatisticsRange | null {
  let first = day,
    last = day
  const valid = (value: string) =>
    /^\d{4}-\d{2}-\d{2}$/.test(value) &&
    dayjs(value).isValid() &&
    dayjs(value).format('YYYY-MM-DD') === value
  if (period === 'month') {
    if (!/^\d{4}-\d{2}$/.test(month) || !valid(month + '-01')) return null
    first = month + '-01'
    last = dayjs(first).endOf('month').format('YYYY-MM-DD')
  } else if (period === 'custom') {
    if (!custom || custom.length !== 2) return null
    first = custom[0]!
    last = custom[1]!
  }
  if (
    !valid(first) ||
    !valid(last) ||
    last < first ||
    (Date.parse(last + 'T00:00:00Z') - Date.parse(first + 'T00:00:00Z')) / 86_400_000 >= 93
  )
    return null
  return {
    start: dayjs.tz(first, zone).valueOf(),
    end: dayjs.tz(dayjs(last).add(1, 'day').format('YYYY-MM-DD'), zone).valueOf(),
    startDate: first,
    endDate: last,
  }
}

/** Bind only saved devices and their declared points; never assume global measurement IDs. */
export function resolveStatisticsSources(
  instances: DeviceInstance[],
  products: Record<string, DeviceProduct>,
  flow: DeviceTopologyFlow,
) {
  const sources: EnergySource[] = [],
    points: StatisticsPoint[] = []
  const nodes = new Map(flow.nodes.map((node) => [node.id, node]))
  const loadMeters = new Set<number>()
  for (const edge of flow.edges) {
    for (const [meterId, loadId] of [
      [edge.source, edge.target],
      [edge.target, edge.source],
    ]) {
      const meter = nodes.get(meterId!),
        load = nodes.get(loadId!)
      if (
        meter &&
        load &&
        deviceKind(meter.data.productName ?? '') === 'meter' &&
        deviceKind(load.data.productName ?? '') === 'load' &&
        meter.data.instanceId
      )
        loadMeters.add(meter.data.instanceId)
    }
  }
  for (const instance of instances) {
    const kind = deviceKind(instance.product_name)
    const measurements = products[instance.product_name]?.measurements ?? []
    const find = (names: string[], unit: StatisticsPoint['unit']) => {
      const measurement = names
        .map((name) => measurements.find((m) => m.name === name))
        .find(Boolean)
      if (!measurement) return undefined
      const factor = (
        { kwh: 1, wh: 0.001, mwh: 1000, kw: 1, w: 0.001, mw: 1000, '%': 1 } as Record<
          string,
          number
        >
      )[(measurement.unit ?? '').trim().toLowerCase()]
      const validUnits =
        unit === 'kWh' ? ['kwh', 'wh', 'mwh'] : unit === 'kW' ? ['kw', 'w', 'mw'] : ['%']
      if (
        factor === undefined ||
        !validUnits.includes((measurement.unit ?? '').trim().toLowerCase())
      )
        return undefined
      return {
        id: `${instance.instance_id}:${measurement.measurement_id}`,
        instanceId: instance.instance_id,
        device: instance.instance_name,
        name: measurement.name,
        pointId: String(measurement.measurement_id),
        unit,
        factor,
        color: STATISTICS_METRICS[points.length % STATISTICS_METRICS.length]!.color,
      }
    }
    const addPoint = (names: string[], unit: 'kW' | '%') => {
      const point = find(names, unit)
      if (point && !points.some((item) => item.id === point.id)) points.push(point)
      return point
    }
    const addSource = (
      key: EnergyKey,
      names: string[],
      boundary: string,
      power?: StatisticsPoint,
    ) => {
      const energy = find(names, 'kWh')
      sources.push({
        id: `${instance.instance_id}:${key}`,
        instanceId: instance.instance_id,
        name: instance.instance_name,
        key,
        energy,
        boundary,
        analysisId: power?.id,
        daily: !!energy?.name.includes('Today'),
      })
    }
    if (kind === 'inverter') {
      const power = addPoint(['Total Power'], 'kW')
      addSource('pv', ['Energy Total', 'Total Energy', 'Energy Today'], 'PV AC output', power)
    } else if (kind === 'hybrid') {
      const power = addPoint(['PV Input Power'], 'kW')
      addPoint(['Inverter AC Output Power'], 'kW')
      addPoint(['Load Power'], 'kW')
      addPoint(['Battery Power'], 'kW')
      addPoint(['Battery SOC'], '%')
      addSource('pv', ['PV Energy Total', 'PV Energy Today'], 'PV DC input', power)
      // Battery counters use the physical battery instance below, avoiding duplicate hybrid totals.
    } else if (kind === 'battery') {
      const charge = addPoint(['Charge Power'], 'kW'),
        discharge = addPoint(['Discharge Power'], 'kW')
      addPoint(['SOC'], '%')
      addSource('charge', ['Charge Energy'], 'Battery DC side', charge)
      addSource('discharge', ['Discharge Energy'], 'Battery DC side', discharge)
    } else if (kind === 'diesel') {
      const power = addPoint(['Diesel Power'], 'kW')
      addSource('diesel', ['Diesel Energy'], 'Generator AC output', power)
    } else if (kind === 'meter') {
      const power = addPoint(['Total Active Power'], 'kW')
      if (loadMeters.has(instance.instance_id))
        addSource('load', ['Total Energy'], 'Load AC input', power)
    } else if (kind === 'pv') {
      // Array-side history remains available, without adding it to inverter-side generation.
      addPoint(['PV Power', 'PV Power (Array)'], 'kW')
    }
  }
  return { sources, points: buildComparisonPoints(instances, products) }
}

export interface StatisticsCell {
  value: number | null
  recorded: number | null
  valid: number
  expected: number
}
function cell(values: (number | null)[]): StatisticsCell {
  const valid = values.filter((value): value is number => value !== null && Number.isFinite(value))
  const recorded = valid.length ? valid.reduce((sum, value) => sum + value, 0) : null
  return {
    value: valid.length && valid.length === values.length ? recorded : null,
    recorded,
    valid: valid.length,
    expected: values.length,
  }
}
export function historySamples(point: StatisticsPoint, series: BatchQueryResponse[]) {
  const response = series.find(
    (item) => item.redis_key === `inst:${point.instanceId}:M` && item.point_id === point.pointId,
  )
  const samples = new Map<number, number | null>()
  for (const sample of response?.data ?? []) {
    const ts = Date.parse(sample.timestamp ?? sample.time ?? '')
    if (!Number.isFinite(ts)) continue
    const value = sample.value
    samples.set(
      ts,
      typeof value === 'number' && Number.isFinite(value) ? value * point.factor : null,
    )
  }
  return [...samples].map(([ts, value]) => ({ ts, value })).sort((a, b) => a.ts - b.ts)
}
/** Hourly display uses the latest recorded reading, never a synthetic mean or interpolation. */
export function pointReadings(
  point: StatisticsPoint,
  series: BatchQueryResponse[],
  hours: number[],
) {
  const samples = historySamples(point, series)
  return hours.map((start) => {
    const records = samples.filter((sample) => sample.ts >= start && sample.ts < start + HOUR)
    return records[records.length - 1]?.value ?? null
  })
}

/** Preserve each hour's observed maximum and its original timestamp for peak annotations. */
export function pointHourlyPeaks(
  point: StatisticsPoint,
  series: BatchQueryResponse[],
  hours: number[],
) {
  const samples = historySamples(point, series)
  const values: (number | null)[] = hours.map(() => null)
  const times: (number | null)[] = hours.map(() => null)
  const start = hours[0]
  if (start === undefined) return { values, times }
  for (const sample of samples) {
    const index = Math.floor((sample.ts - start) / HOUR)
    if (index < 0 || index >= hours.length || sample.value === null) continue
    if (values[index] == null || sample.value > values[index]!) {
      values[index] = sample.value
      times[index] = sample.ts
    }
  }
  return { values, times }
}

export interface PointSampleSummary {
  minimum: number | null
  minimumTime: number | null
  maximum: number | null
  maximumTime: number | null
  average: number | null
}
/**
 * Extremes come from every raw sample; the average is time-weighted, holding each sample until
 * the next one for at most one hour so that history gaps do not stretch a single reading.
 */
export function pointSampleSummary(
  point: StatisticsPoint,
  series: BatchQueryResponse[],
  start: number,
  end: number,
): PointSampleSummary {
  const samples = historySamples(point, series).filter(
    (sample): sample is { ts: number; value: number } =>
      sample.value !== null && sample.ts >= start && sample.ts < end,
  )
  const first = samples[0]
  if (!first)
    return { minimum: null, minimumTime: null, maximum: null, maximumTime: null, average: null }
  let minimum = first,
    maximum = first,
    weighted = 0,
    weight = 0
  samples.forEach((sample, index) => {
    if (sample.value < minimum.value) minimum = sample
    if (sample.value > maximum.value) maximum = sample
    const next = samples[index + 1]
    if (!next) return
    const span = Math.min(next.ts - sample.ts, HOUR)
    weighted += sample.value * span
    weight += span
  })
  return {
    minimum: minimum.value,
    minimumTime: minimum.ts,
    maximum: maximum.value,
    maximumTime: maximum.ts,
    average: weight ? weighted / weight : first.value,
  }
}

export function statisticsPeak(values: (number | null)[]): { index: number; value: number } | null {
  let peak: { index: number; value: number } | null = null
  values.forEach((value, index) => {
    if (value !== null && Number.isFinite(value) && (!peak || value > peak.value))
      peak = { index, value }
  })
  return peak
}

/**
 * History is sampled at collection time (e.g. every 30 s), not on the hour, so a counter's
 * reading at a boundary is its latest sample no later than the boundary and within this window.
 */
export const BOUNDARY_TOLERANCE = 5 * 60_000
function boundaryReading(samples: { ts: number; value: number | null }[], at: number) {
  let reading: { ts: number; value: number | null } | undefined
  for (const sample of samples) {
    if (sample.ts > at) break
    reading = sample
  }
  return reading && reading.value !== null && at - reading.ts <= BOUNDARY_TOLERANCE
    ? { ts: reading.ts, value: reading.value }
    : undefined
}

/** Counters can be summed only when they meter the same boundary (e.g. not PV AC with PV DC). */
export function sourcesCombinable(sources: Pick<EnergySource, 'boundary'>[]) {
  return sources.length > 0 && sources.every((source) => source.boundary === sources[0]!.boundary)
}

/** Exact bucket boundaries are required for counter differences; gaps/resets stay unknown. */
export function buildProductionStatistics(
  sources: EnergySource[],
  series: BatchQueryResponse[],
  range: StatisticsRange,
  now = Date.now(),
  aggregated = false,
) {
  const end = Math.min(range.end, now)
  const hours: number[] = []
  for (let ts = range.start; ts < end; ts += HOUR) hours.push(ts)
  const sourceRows = sources.map((source) => {
    const samples = source.energy ? historySamples(source.energy, series) : []
    const values = hours.map((start) => {
      const finish = start + HOUR
      if (finish > end || aggregated) return null
      const first = boundaryReading(samples, start),
        last = boundaryReading(samples, finish)
      if (!first || !last) return null
      const records = samples.filter((sample) => sample.ts >= first.ts && sample.ts <= last.ts)
      if (records.some((sample) => sample.value === null)) return null
      let resets = 0
      for (let i = 1; i < records.length; i++)
        if (records[i]!.value! < records[i - 1]!.value!) resets++
      if (!resets) return last.value - first.value
      // A daily counter restarts from zero at local midnight; any other drop is a fault.
      const midnight = statisticsDate(start - 1) !== statisticsDate(start)
      return source.daily && midnight && resets === 1 ? last.value : null
    })
    const response =
      source.energy &&
      series.find(
        (item) =>
          item.redis_key === `inst:${source.instanceId}:M` &&
          item.point_id === source.energy!.pointId,
      )
    return {
      ...source,
      values,
      total: cell(values),
      limited: !!response && response.count >= HISTORY_LIMIT,
    }
  })
  const metricHours = Object.fromEntries(
    ENERGY_KEYS.map((key) => {
      const matching = sourceRows.filter((source) => source.key === key)
      // Same-type devices are summed; an hour is known only when every device recorded it.
      return [
        key,
        hours.map((_, index) => {
          if (!sourcesCombinable(matching)) return null
          let sum = 0
          for (const source of matching) {
            const value = source.values[index]
            if (value == null) return null
            sum += value
          }
          return sum
        }),
      ]
    }),
  ) as Record<EnergyKey, (number | null)[]>
  const grouped = hours.length > 48
  const buckets = new Map<string, number[]>()
  hours.forEach((ts, index) => {
    const key = grouped ? statisticsDate(ts) : String(ts)
    buckets.set(key, [...(buckets.get(key) ?? []), index])
  })
  const rows = [...buckets].map(([key, indices]) => ({
    key,
    date: statisticsDate(hours[indices[0]!]!),
    label: grouped
      ? statisticsDate(hours[indices[0]!]!)
      : statisticsTime(hours[indices[0]!]!, true),
    cells: Object.fromEntries(
      ENERGY_KEYS.map((metric) => [
        metric,
        cell(indices.map((index) => metricHours[metric][index] ?? null)),
      ]),
    ) as Record<EnergyKey, StatisticsCell>,
  }))
  const expected = sourceRows.reduce((sum, source) => sum + source.total.expected, 0)
  const valid = sourceRows.reduce((sum, source) => sum + source.total.valid, 0)
  return {
    hours,
    rows,
    sourceRows,
    grouped,
    hourly: metricHours,
    totals: Object.fromEntries(ENERGY_KEYS.map((key) => [key, cell(metricHours[key])])) as Record<
      EnergyKey,
      StatisticsCell
    >,
    coverage: expected ? (valid / expected) * 100 : null,
    valid,
    expected,
    ongoing: now < range.end && now > range.start,
    status: valid === 0 ? 'No data' : valid === expected ? 'Complete' : 'Partial',
    limited: sourceRows.some((source) => source.limited),
  }
}
