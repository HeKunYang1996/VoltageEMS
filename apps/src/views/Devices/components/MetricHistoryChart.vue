<template>
  <div class="metric-history">
    <span v-if="selectionMessage" class="metric-history__message">{{ selectionMessage }}</span>
    <span v-else-if="loading" class="metric-history__message" role="status">Loading history…</span>
    <div v-else-if="error" class="metric-history__message" role="alert">
      {{ error }} <el-button text @click="revision++">Retry</el-button>
    </div>
    <LineChart
      v-else-if="histories.some((history) => history.some((sample) => sample.value !== null))"
      :x-axios-option="xAxis"
      :y-axios-option="yAxis"
      :series="series"
      :grid-config="historyGrid"
      :show-toolbox="false"
      :area-opacity="phases?.length ? 0 : undefined"
      :show-legend="!phases?.length"
      :y-min="yRange.min"
      :y-max="yRange.max"
    />
    <div v-else class="metric-history__message">No historical data</div>
  </div>
</template>
<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import type { DeviceMetric } from '@/types/deviceCenter'
import type { HistoryDataPoint } from '@/types/Statistics/OverView'
import { batchQueryHistory } from '@/api/Statistic/overview'
import LineChart from '@/components/charts/lineChart.vue'
import { sampleHistory } from '@/utils/deviceCenterSample'
import { monitorSeriesColor } from '@/utils/deviceDetailPresentation'
const props = defineProps<{
  instanceId: number
  metric: DeviceMetric
  hours: number
  /** Undefined uses the rolling preset; null awaits a custom selection. */
  range?: [number, number] | null
  mock: boolean
  /** Grouped readings share the same timeline and one line per point. */
  phases?: DeviceMetric[]
}>()
const loading = ref(false)
const error = ref('')
const histories = ref<HistoryDataPoint[][]>([])
const revision = ref(0)
const tracked = () => (props.phases?.length ? props.phases : [props.metric])
// Strings keep chart inputs stable while live values replace the metric objects.
const trackedKey = computed(() =>
  JSON.stringify(tracked().map((metric) => [metric.id, metric.name, metric.unit])),
)
const trackedDefinitions = computed(
  () => JSON.parse(trackedKey.value) as Array<[number, string, string]>,
)
const units = computed(() => [
  ...new Set(trackedDefinitions.value.map(([, , unit]) => unit).filter(Boolean)),
])
const metricUnit = computed(() => (units.value.length === 1 ? units.value[0]! : ''))
const seriesLabels = computed(() =>
  trackedDefinitions.value.map(([, name, unit]) =>
    units.value.length > 1 && unit ? `${name} (${unit})` : name,
  ),
)
const timeline = computed(() =>
  [
    ...new Set(histories.value.flatMap((history) => history.map((sample) => sample.timestamp!))),
  ].sort((a, b) => Date.parse(a) - Date.parse(b)),
)
const selectionMessage = computed(() => {
  if (props.range === null) return 'Select a start and end time'
  if (props.range && (!props.range.every(Number.isFinite) || props.range[1] <= props.range[0]))
    return 'Select a valid time range'
  return ''
})
const showDates = computed(() =>
  props.range
    ? props.range[1] - props.range[0] > 24 * 3600_000 ||
      new Date(props.range[0]).toDateString() !== new Date(props.range[1]).toDateString()
    : props.hours > 24,
)
const xAxis = computed(() => ({
  xAxiosData: timeline.value.map((timestamp) =>
    showDates.value
      ? new Date(timestamp).toLocaleString([], {
          month: '2-digit',
          day: '2-digit',
          hour: '2-digit',
          minute: '2-digit',
          hour12: false,
        })
      : new Date(timestamp).toLocaleTimeString([], {
          hour: '2-digit',
          minute: '2-digit',
          hour12: false,
        }),
  ),
}))
const yAxis = computed(() => ({ yUnit: metricUnit.value }))
/** Voltage and frequency sit in a narrow band far from zero, so they get a fitted axis. */
const FITTED_UNITS = new Set(['v', 'kv', 'hz'])
const yRange = computed(() => {
  if (!FITTED_UNITS.has(metricUnit.value.toLowerCase())) return {}
  const values = series.value.flatMap((item) =>
    item.data.filter((value): value is number => value !== null),
  )
  if (!values.length) return {}
  const min = Math.min(...values),
    max = Math.max(...values)
  if (min <= 0 || (max - min) / max > 0.3) return {}
  const span = Math.max(max - min, max * 0.002)
  // Bounds on a 1/2/5 step keep the axis labels round once ECharts splits the range.
  const raw = (span * 1.4) / 5
  const magnitude = 10 ** Math.floor(Math.log10(raw))
  const step = magnitude * ([1, 2, 5].find((factor) => factor * magnitude >= raw) ?? 10)
  return {
    min: Number((Math.floor((min - span * 0.2) / step) * step).toPrecision(12)),
    max: Number((Math.ceil((max + span * 0.2) / step) * step).toPrecision(12)),
  }
})
const historyGrid = computed(() => ({
  left: 45,
  right: showDates.value ? 55 : 25,
  top: props.phases?.length ? 26 : 36,
  bottom: 35,
}))
const series = computed(() =>
  seriesLabels.value.map((name, index) => {
    const values = new Map(
      (histories.value[index] ?? []).map((sample) => [sample.timestamp, sample.value]),
    )
    return {
      name,
      data: timeline.value.map((timestamp) => values.get(timestamp) ?? null),
      color: monitorSeriesColor(index),
    }
  }),
)
watch(
  [
    () => props.instanceId,
    trackedKey,
    () => props.hours,
    () => props.mock,
    () => props.range === null,
    () => props.range?.[0],
    () => props.range?.[1],
    revision,
  ],
  async (_, __, onCleanup) => {
    const controller = new AbortController()
    onCleanup(() => controller.abort())
    histories.value = []
    error.value = ''
    loading.value = false
    if (selectionMessage.value) return
    const end = props.range?.[1] ?? Date.now()
    const start = props.range?.[0] ?? end - props.hours * 3600_000
    const metrics = tracked()
    if (props.mock) {
      histories.value = metrics.map((metric) => sampleHistory(metric, start, end))
      return
    }
    loading.value = true
    const key = `inst:${props.instanceId}:M`
    const points = metrics.map((metric) => String(metric.id))
    try {
      const response = await batchQueryHistory(
        {
          start_time: new Date(start).toISOString(),
          end_time: new Date(end).toISOString(),
          interval_seconds: Math.max(1, Math.ceil((end - start) / 1000 / 120)),
          series: points.map((point) => ({ redis_key: key, point_id: point })),
        },
        controller.signal,
      )
      if (controller.signal.aborted) return
      if (!response.success) throw Error('History unavailable')
      histories.value = points.map((point) =>
        [
          ...(response.data?.series.find(
            (item) => item.redis_key === key && String(item.point_id) === point,
          )?.data ?? []),
        ]
          .filter((sample) => sample.timestamp && Number.isFinite(Date.parse(sample.timestamp)))
          .sort((a, b) => Date.parse(a.timestamp!) - Date.parse(b.timestamp!)),
      )
    } catch {
      if (!controller.signal.aborted) error.value = 'Unable to load history.'
    } finally {
      if (!controller.signal.aborted) loading.value = false
    }
  },
  { immediate: true },
)
</script>
<style scoped lang="scss">
.metric-history {
  flex: 1;
  min-height: 0;
  height: 100%;
  position: relative;
  &__message {
    display: flex;
    align-items: center;
    justify-content: center;
    height: 100%;
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-sm);
  }
}
</style>
