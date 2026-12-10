import dayjs from 'dayjs'
import utc from 'dayjs/plugin/utc'
import type { BatchQueryResponse } from '@/types/Statistics/OverView'
import {
  buildProductionStatistics,
  historySamples,
  pointReadings,
  pointSampleSummary,
  resolveStatisticsRange,
  statisticsDate,
  statisticsPeak,
  STATISTICS_ZONE,
  type ReportPeriod,
  type StatisticsPoint,
  type StatisticsRange,
} from './productionStatistics'

dayjs.extend(utc)

export type ProductionStatistics = ReturnType<typeof buildProductionStatistics>

/** Rated values read from device properties (product library `P`), normalised to kW / kWh. */
export interface DeviceRatings {
  /** Battery `Max Capacity`, kWh. */
  capacity?: number
  /** Generator `Max Power`, kW. */
  maxPower?: number
  /** Generator `Fuel Consumption Rate`, L/kWh. */
  fuelRate?: number
}
export type DeviceRatingMap = Record<number, DeviceRatings>

export interface StatisticsIndicators {
  selfSufficiency: number | null
  equivalentCycles: number | null
}

const DAY = 86_400_000

/** Day → previous day, month → previous month, custom → the same number of days just before. */
export function previousStatisticsRange(
  period: ReportPeriod,
  range: StatisticsRange,
  zone = STATISTICS_ZONE,
): StatisticsRange | null {
  if (period === 'month')
    return resolveStatisticsRange(
      'month',
      '',
      dayjs.utc(range.startDate).subtract(1, 'month').format('YYYY-MM'),
      null,
      zone,
    )
  const days =
    (Date.parse(range.endDate + 'T00:00:00Z') - Date.parse(range.startDate + 'T00:00:00Z')) / DAY +
    1
  const last = dayjs.utc(range.startDate).subtract(1, 'day')
  if (period === 'day')
    return resolveStatisticsRange('day', last.format('YYYY-MM-DD'), '', null, zone)
  return resolveStatisticsRange(
    'custom',
    '',
    '',
    [last.subtract(days - 1, 'day').format('YYYY-MM-DD'), last.format('YYYY-MM-DD')],
    zone,
  )
}

export function previousPeriodLabel(period: ReportPeriod) {
  return period === 'day'
    ? 'previous day'
    : period === 'month'
      ? 'previous month'
      : 'previous period'
}

/** Percentage change; null when either side is unknown or the baseline is zero. */
export function statisticsChange(current: number | null, previous: number | null | undefined) {
  if (current == null || previous == null || previous <= 0) return null
  return ((current - previous) / previous) * 100
}

/** Off-grid: storage only shifts PV or diesel energy, so PV ÷ (PV + Diesel). */
function selfSufficiency(pv: number | null, diesel: number | null) {
  return pv != null && diesel != null && pv + diesel > 0 ? (pv / (pv + diesel)) * 100 : null
}

/**
 * Off-grid derived indicators (see docs/Statistics-指标字典.md §3 / §7).
 * Energy-based ratios need complete totals.
 */
export function buildStatisticsIndicators(
  data: ProductionStatistics,
  ratings: DeviceRatingMap,
): StatisticsIndicators {
  const has = (key: string) => data.sourceRows.some((source) => source.key === key)

  const batteries = data.sourceRows.filter((source) => source.key === 'discharge')
  const capacities = batteries.map((source) => ratings[source.instanceId]?.capacity)
  const capacity = capacities.every((value) => value && value > 0)
    ? capacities.reduce((sum: number, value) => sum + value!, 0)
    : 0
  const discharge = data.totals.discharge.value
  return {
    selfSufficiency: selfSufficiency(
      data.totals.pv.value,
      has('diesel') ? data.totals.diesel.value : 0,
    ),
    equivalentCycles: capacity && discharge != null ? discharge / capacity : null,
  }
}

export const LOAD_RATE_BANDS = ['<30%', '30–50%', '50–70%', '70–90%', '≥90%'] as const
const LOAD_RATE_LIMITS = [30, 50, 70, 90]

export interface DieselOperation {
  /** Device-hours in which a generator energy counter increased. */
  runtime: number
  /** Running hours per load-rate band; null when any generator lacks `Max Power`. */
  bands: number[] | null
  averageRate: number | null
  lowLoadShare: number | null
  /** Estimated litres; null when any generator lacks a complete total or `Fuel Consumption Rate`. */
  fuel: number | null
}

/**
 * Load rate = hourly energy (the hour's average kW) ÷ rated `Max Power`, per generator, so
 * that brief peaks or the last reading of an hour do not distort the distribution.
 */
export function buildDieselOperation(
  data: ProductionStatistics,
  ratings: DeviceRatingMap,
): DieselOperation | null {
  const generators = data.sourceRows.filter((source) => source.key === 'diesel')
  if (!generators.length) return null
  const bands = LOAD_RATE_BANDS.map(() => 0)
  let runtime = 0,
    rated = true,
    rateSum = 0,
    fuel: number | null = 0
  for (const source of generators) {
    const rating = ratings[source.instanceId]
    if (!rating?.maxPower) rated = false
    for (const value of source.values) {
      if (value == null || value <= 0) continue
      runtime++
      if (!rating?.maxPower) continue
      const rate = (value / rating.maxPower) * 100
      const band = LOAD_RATE_LIMITS.findIndex((limit) => rate < limit)
      bands[band < 0 ? LOAD_RATE_LIMITS.length : band]!++
      rateSum += rate
    }
    fuel =
      fuel != null && rating?.fuelRate && source.total.value != null
        ? fuel + source.total.value * rating.fuelRate
        : null
  }
  return {
    runtime,
    bands: rated ? bands : null,
    averageRate: rated && runtime ? rateSum / runtime : null,
    lowLoadShare: rated && runtime ? (bands[0]! / runtime) * 100 : null,
    fuel,
  }
}

export const SOC_BANDS = [
  { label: 'Low', range: '<20%', color: '#ff8c7a' },
  { label: 'Normal', range: '20–80%', color: '#69cbff' },
  { label: 'High', range: '>80%', color: '#8bdc81' },
] as const

/** Hours per SOC band use the same hourly readings as the storage chart. */
export function buildSocProfile(
  soc: StatisticsPoint,
  series: BatchQueryResponse[],
  hours: number[],
  start: number,
  end: number,
) {
  const bands = SOC_BANDS.map(() => 0)
  for (const value of pointReadings(soc, series, hours)) {
    if (value == null) continue
    bands[value < 20 ? 0 : value > 80 ? 2 : 1]!++
  }
  const summary = pointSampleSummary(soc, series, start, end)
  return {
    bands,
    recorded: bands.reduce((sum, value) => sum + value, 0),
    average: summary.average,
    minimum: summary.minimum,
    minimumTime: summary.minimumTime,
    maximum: summary.maximum,
    maximumTime: summary.maximumTime,
  }
}

/** Per-day SOC extremes from every sample, aligned with `dates`. */
export function dailySocRange(
  soc: StatisticsPoint,
  series: BatchQueryResponse[],
  dates: string[],
  start: number,
  end: number,
) {
  const days = new Map<string, { min: number; max: number }>()
  for (const sample of historySamples(soc, series)) {
    if (sample.value === null || sample.ts < start || sample.ts >= end) continue
    const date = statisticsDate(sample.ts)
    const day = days.get(date)
    if (!day) days.set(date, { min: sample.value, max: sample.value })
    else {
      day.min = Math.min(day.min, sample.value)
      day.max = Math.max(day.max, sample.value)
    }
  }
  return {
    min: dates.map((date) => days.get(date)?.min ?? null),
    max: dates.map((date) => days.get(date)?.max ?? null),
  }
}

/** Per-day totals of one device's energy source, aligned with `dates`. */
export function dailySourceEnergy(
  data: ProductionStatistics,
  sourceId: string | undefined,
  dates: string[],
) {
  const source = data.sourceRows.find((item) => item.id === sourceId)
  return dates.map((date) => {
    if (!source) return null
    let sum = 0
    for (let index = 0; index < data.hours.length; index++) {
      if (statisticsDate(data.hours[index]!) !== date) continue
      const value = source.values[index]
      if (value == null) return null
      sum += value
    }
    return sum
  })
}

/** Daily generation and self-sufficiency, using the same complete-day rule as the totals. */
export function dailyGenerationTrend(data: ProductionStatistics) {
  const hasDiesel = data.sourceRows.some((source) => source.key === 'diesel')
  return data.rows.map((row) => {
    const pv = row.cells.pv.value
    const diesel = hasDiesel ? row.cells.diesel.value : 0
    return { date: row.date, pv, diesel, selfSufficiency: selfSufficiency(pv, diesel) }
  })
}
