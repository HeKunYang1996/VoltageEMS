import { computed, onMounted, onScopeDispose, ref, shallowRef, watch, type Ref } from 'vue'
import { useRoute } from 'vue-router'
import { createStatisticsSample } from '@/utils/statisticsSample'
import { isSampleDataEnabled } from '@/utils/sampleData'
import {
  getDeviceProperties,
  getOverviewTopology,
  getOverviewInstances,
  getOverviewProduct,
} from '@/api/deviceCenter'
import { batchQueryHistory } from '@/api/Statistic/overview'
import type { BatchQueryResponse } from '@/types/Statistics/OverView'
import type { DeviceInstance, DeviceProperty } from '@/types/deviceCenter'
import { deviceKind } from '@/utils/deviceCenter'
import {
  buildProductionStatistics,
  HISTORY_LIMIT,
  resolveStatisticsRange,
  resolveStatisticsSources,
  statisticsDate,
  type EnergySource,
  type ReportPeriod,
  type StatisticsPoint,
  type StatisticsRange,
} from '@/utils/productionStatistics'
import {
  previousStatisticsRange,
  type DeviceRatingMap,
  type DeviceRatings,
} from '@/utils/statisticsIndicators'

const UNIT_FACTORS: Record<string, Record<string, number>> = {
  kWh: { kwh: 1, wh: 0.001, mwh: 1000 },
  kW: { kw: 1, w: 0.001, mw: 1000 },
  'L/kWh': { 'l/kwh': 1 },
}

/** A positive numeric property normalised to `unit`; missing or blank units assume `unit`. */
function ratedProperty(properties: DeviceProperty[], name: string, unit: string) {
  const property = properties.find((item) => item.name === name)
  const factor = UNIT_FACTORS[unit]![(property?.unit || unit).trim().toLowerCase()]
  const value = Number(property?.value)
  return factor && property?.value !== '' && Number.isFinite(value) && value > 0
    ? value * factor
    : undefined
}

function deviceRatings(kind: string, properties: DeviceProperty[]): DeviceRatings {
  return kind === 'battery'
    ? { capacity: ratedProperty(properties, 'Max Capacity', 'kWh') }
    : {
        maxPower: ratedProperty(properties, 'Max Power', 'kW'),
        fuelRate: ratedProperty(properties, 'Fuel Consumption Rate', 'L/kWh'),
      }
}

async function fetchHistory(
  range: StatisticsRange,
  end: number,
  points: StatisticsPoint[],
  signal: AbortSignal,
) {
  const unique = [...new Map(points.map((point) => [point.id, point])).values()]
  const series: BatchQueryResponse[] = []
  let aggregated = false
  // The deployed history contract may return raw records rather than aggregates.
  // Respect its 20-series / 5000-record limits and expose truncation explicitly.
  for (let offset = 0; offset < unique.length; offset += 20) {
    const response = await batchQueryHistory(
      {
        start_time: new Date(range.start).toISOString(),
        end_time: new Date(end).toISOString(),
        limit_per_series: HISTORY_LIMIT,
        series: unique.slice(offset, offset + 20).map((point) => ({
          redis_key: `inst:${point.instanceId}:M`,
          point_id: point.pointId,
        })),
      },
      signal,
    )
    if (!response.success || !Array.isArray(response.data?.series))
      throw new Error('History unavailable')
    series.push(...response.data.series)
    if (response.data.aggregation || response.data.interval_seconds) aggregated = true
  }
  return { series, aggregated }
}

export function useProductionStatistics(
  selected?: Ref<string[]>,
  options: { storage?: boolean; power?: boolean; compare?: boolean } = {},
) {
  const route = useRoute()
  const sampleMode = computed(() => isSampleDataEnabled() && route.query.data !== 'live')
  const text = (key: string, fallback: string) =>
    typeof route.query[key] === 'string' ? String(route.query[key]) : fallback
  const today = statisticsDate(Date.now())
  const period = ref<ReportPeriod>(
    ['day', 'month', 'custom'].includes(text('period', 'day'))
      ? (text('period', 'day') as ReportPeriod)
      : 'day',
  )
  const day = ref(text('day', today))
  const month = ref(text('month', today.slice(0, 7)))
  const custom = ref<string[] | null>([text('from', today), text('to', today)])
  const range = computed(() =>
    resolveStatisticsRange(period.value, day.value, month.value, custom.value),
  )
  const query = computed(() => ({
    data: sampleMode.value ? 'sample' : 'live',
    period: period.value,
    day: day.value,
    month: month.value,
    from: custom.value?.[0] ?? '',
    to: custom.value?.[1] ?? '',
  }))
  const sources = shallowRef<EnergySource[]>([])
  const points = shallowRef<StatisticsPoint[]>([])
  const series = shallowRef<BatchQueryResponse[]>([])
  const previousSeries = shallowRef<BatchQueryResponse[]>([])
  const ratings = shallowRef<DeviceRatingMap>({})
  const metadataLoading = ref(true),
    historyLoading = ref(false)
  const metadataError = ref(false),
    historyError = ref(false),
    pointError = ref(false)
  const aggregated = ref(false)
  const queryNow = ref(Date.now())
  let metadataVersion = 0,
    historyVersion = 0,
    disposed = false
  let controller: AbortController | undefined
  const requestedPoints = computed(() =>
    selected
      ? points.value.filter((point) => selected.value.includes(point.id))
      : [
          ...sources.value.flatMap((source) => (source.energy ? [source.energy] : [])),
          ...(options.power
            ? points.value.filter(
                (point) =>
                  point.unit === 'kW' &&
                  (sources.value.some((source) => source.analysisId === point.id) ||
                    /^(Charge|Discharge) Power$/i.test(point.name)),
              )
            : []),
          ...(options.storage
            ? points.value.filter((point) => /\bSOC\b/i.test(point.name) && point.unit === '%')
            : []),
        ],
  )
  const loading = computed(() => metadataLoading.value || historyLoading.value)
  const data = computed(() =>
    range.value
      ? buildProductionStatistics(
          sources.value,
          series.value,
          range.value,
          queryNow.value,
          aggregated.value,
        )
      : null,
  )
  const limited = computed(() => series.value.some((item) => item.count >= HISTORY_LIMIT))
  const previousRange = computed(() =>
    range.value ? previousStatisticsRange(period.value, range.value) : null,
  )
  /** An ongoing period is compared with the same elapsed span of the previous one. */
  const previousData = computed(() => {
    const current = range.value,
      previous = previousRange.value
    if (!options.compare || !current || !previous || !previousSeries.value.length) return null
    const elapsed = Math.min(queryNow.value, current.end) - current.start
    return buildProductionStatistics(
      sources.value,
      previousSeries.value,
      previous,
      Math.min(previous.end, previous.start + elapsed),
    )
  })

  async function loadPrevious(version: number, signal: AbortSignal) {
    const previous = previousRange.value,
      current = range.value
    const energy = sources.value.flatMap((source) => (source.energy ? [source.energy] : []))
    if (!options.compare || !previous || !current || !energy.length) return
    const end = Math.min(previous.end, previous.start + (queryNow.value - current.start))
    try {
      const result = await fetchHistory(previous, end, energy, signal)
      // Aggregated samples cannot be differenced, so they never form a comparison baseline.
      if (version === historyVersion && !result.aggregated) previousSeries.value = result.series
    } catch {
      // The comparison is supplementary; failures simply hide it.
    }
  }

  async function loadHistory() {
    const version = ++historyVersion
    controller?.abort()
    series.value = []
    previousSeries.value = []
    historyError.value = false
    aggregated.value = false
    historyLoading.value = false
    queryNow.value = Date.now()
    const currentRange = range.value
    if (sampleMode.value) {
      metadataLoading.value = false
      metadataError.value = false
      pointError.value = false
      if (currentRange) {
        const sample = createStatisticsSample(currentRange)
        sources.value = sample.sources
        // Keep selection definitions stable while filters change.
        if (!points.value.length || !points.value[0]!.id.startsWith('sample-'))
          points.value = sample.points
        series.value = sample.series
        ratings.value = sample.ratings
        queryNow.value = currentRange.end
        if (options.compare && previousRange.value)
          previousSeries.value = createStatisticsSample(previousRange.value).series
      }
      return
    }
    if (
      disposed ||
      metadataLoading.value ||
      !currentRange ||
      !requestedPoints.value.length ||
      currentRange.start >= queryNow.value
    )
      return
    controller = new AbortController()
    const signal = controller.signal
    historyLoading.value = true
    try {
      const result = await fetchHistory(
        currentRange,
        Math.min(currentRange.end, queryNow.value),
        requestedPoints.value,
        signal,
      )
      if (disposed || version !== historyVersion) return
      aggregated.value = result.aggregated
      series.value = result.series
      void loadPrevious(version, signal)
    } catch {
      if (!disposed && version === historyVersion && !signal.aborted) historyError.value = true
    } finally {
      if (!disposed && version === historyVersion) historyLoading.value = false
    }
  }
  /** Battery and generator ratings; a failed device only hides the indicators that need it. */
  async function loadRatings(instances: DeviceInstance[], version: number) {
    const rated = instances.filter((instance) =>
      ['battery', 'diesel'].includes(deviceKind(instance.product_name)),
    )
    const results = await Promise.allSettled(
      rated.map(async (instance) => ({
        id: instance.instance_id,
        ratings: deviceRatings(
          deviceKind(instance.product_name),
          await getDeviceProperties(instance.instance_id),
        ),
      })),
    )
    if (disposed || version !== metadataVersion) return
    ratings.value = Object.fromEntries(
      results.flatMap((result) =>
        result.status === 'fulfilled' ? [[result.value.id, result.value.ratings]] : [],
      ),
    )
  }
  async function loadSources() {
    const version = ++metadataVersion
    metadataLoading.value = true
    metadataError.value = false
    pointError.value = false
    sources.value = []
    points.value = []
    ratings.value = {}
    if (sampleMode.value) {
      void loadHistory()
      return
    }
    try {
      const flow = await getOverviewTopology()
      const ids = [
        ...new Set(
          flow.nodes.flatMap((node) =>
            typeof node.data.instanceId === 'number' && node.data.instanceId > 0
              ? [node.data.instanceId]
              : [],
          ),
        ),
      ]
      const instances = await getOverviewInstances(ids)
      if (instances.length !== ids.length) throw new Error('Device metadata incomplete')
      const names = [...new Set(instances.map((instance) => instance.product_name))]
      const products: Record<string, Awaited<ReturnType<typeof getOverviewProduct>>> = {}
      for (let offset = 0; offset < names.length; offset += 6) {
        const chunk = names.slice(offset, offset + 6)
        const results = await Promise.allSettled(chunk.map(getOverviewProduct))
        if (disposed || version !== metadataVersion) return
        results.forEach((result, index) => {
          if (result.status === 'fulfilled') products[chunk[index]!] = result.value
          else pointError.value = true
        })
      }
      if (disposed || version !== metadataVersion) return
      const resolved = resolveStatisticsSources(instances, products, flow)
      sources.value = resolved.sources
      points.value = resolved.points
      if (options.storage) void loadRatings(instances, version)
    } catch {
      if (!disposed && version === metadataVersion) metadataError.value = true
    } finally {
      if (!disposed && version === metadataVersion) metadataLoading.value = false
    }
  }
  watch(
    [range, () => (sampleMode.value ? '' : JSON.stringify(requestedPoints.value)), metadataLoading],
    () => {
      void loadHistory()
    },
    { flush: 'post' },
  )
  watch(
    sampleMode,
    () => {
      sources.value = []
      points.value = []
      void loadSources()
    },
    { flush: 'sync' },
  )
  onMounted(() => {
    void loadSources()
  })
  onScopeDispose(() => {
    disposed = true
    metadataVersion++
    historyVersion++
    controller?.abort()
  })
  function refresh() {
    if (metadataError.value || pointError.value) void loadSources()
    else void loadHistory()
  }
  return {
    sampleMode,
    period,
    day,
    month,
    custom,
    range,
    query,
    sources,
    points,
    series,
    loading,
    metadataError,
    historyError,
    pointError,
    limited,
    aggregated,
    data,
    previousRange,
    previousData,
    ratings,
    refresh,
    loadSources,
  }
}
