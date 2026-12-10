<template>
  <section class="device-history">
    <div class="device-history__toolbar">
      <label
        >Metric
        <el-select v-model="pointId" placeholder="Select metric" :teleported="false">
          <el-option
            v-for="point in points"
            :key="point.measurement_id"
            :label="point.name"
            :value="point.measurement_id"
          />
        </el-select>
      </label>
      <label
        >Time range
        <el-select v-model="hours" :teleported="false">
          <el-option label="Last hour" :value="1" /><el-option
            label="Last 24 hours"
            :value="24"
          /><el-option label="Last 7 days" :value="168" />
        </el-select>
      </label>
      <el-button :disabled="pointId === null" @click="revision++">Refresh</el-button>
    </div>
    <LoadingBg :loading="loading">
      <el-alert v-if="error" :title="error" type="error" show-icon :closable="false" />
      <div v-if="history.some((point) => point.value !== null)" class="device-history__chart">
        <LineChart
          :x-axios-option="{
            xAxiosData: history.map((point) => new Date(point.timestamp!).toLocaleString()),
          }"
          :y-axios-option="{ yUnit: selectedPoint?.unit ?? '' }"
          :series="series"
          :title="selectedPoint?.name"
          :grid-config="{ left: 55, right: 25, top: 45, bottom: 55 }"
          :show-toolbox="false"
        />
      </div>
      <el-empty v-else-if="!loading && !error" description="No historical data for this period" />
    </LoadingBg>
  </section>
</template>
<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import type { DeviceMeasurement } from '@/types/deviceCenter'
import type { HistoryDataPoint } from '@/types/Statistics/OverView'
import { batchQueryHistory } from '@/api/Statistic/overview'
import LineChart from '@/components/charts/lineChart.vue'
import LoadingBg from '@/components/common/LoadingBg.vue'

const props = defineProps<{ instanceId: number; points: DeviceMeasurement[] }>()
const pointId = ref<number | null>(null)
const hours = ref(24)
const revision = ref(0)
const loading = ref(false)
const error = ref('')
const history = ref<HistoryDataPoint[]>([])
const selectedPoint = computed(() =>
  props.points.find((point) => point.measurement_id === pointId.value),
)
const series = computed(() => [
  {
    name: selectedPoint.value?.name ?? '',
    data: history.value.map((point) => point.value),
    color: 'var(--vt-color-chart-pv)',
  },
])
watch(
  () => props.points,
  (points) => {
    if (!points.some((point) => point.measurement_id === pointId.value))
      pointId.value = points[0]?.measurement_id ?? null
  },
  { immediate: true },
)
watch(
  [() => props.instanceId, pointId, hours, revision],
  async ([id, point], _, onCleanup) => {
    history.value = []
    error.value = ''
    loading.value = false
    if (point === null) return
    const controller = new AbortController()
    onCleanup(() => controller.abort())
    loading.value = true
    const end = Date.now()
    const key = `inst:${id}:M`
    try {
      const response = await batchQueryHistory(
        {
          start_time: new Date(end - hours.value * 3600_000).toISOString(),
          end_time: new Date(end).toISOString(),
          interval_seconds: Math.max(1, Math.ceil((hours.value * 3600) / 240)),
          series: [{ redis_key: key, point_id: String(point) }],
        },
        controller.signal,
      )
      if (controller.signal.aborted) return
      if (!response.success) throw new Error('History unavailable')
      history.value = [
        ...(response.data?.series.find(
          (series) => series.redis_key === key && String(series.point_id) === String(point),
        )?.data ?? []),
      ]
        .filter((sample) => sample.timestamp && Number.isFinite(Date.parse(sample.timestamp)))
        .sort((a, b) => Date.parse(a.timestamp!) - Date.parse(b.timestamp!))
    } catch {
      if (!controller.signal.aborted)
        error.value = 'Unable to load historical data. Please try again.'
    } finally {
      if (!controller.signal.aborted) loading.value = false
    }
  },
  { immediate: true },
)
</script>
<style scoped lang="scss">
.device-history {
  &__toolbar {
    display: flex;
    align-items: flex-end;
    flex-wrap: wrap;
    gap: 0.16rem;
    margin-bottom: 0.24rem;
    label {
      display: grid;
      gap: 0.08rem;
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-sm);
      width: 2.4rem;
      max-width: 100%;
    }
  }
  &__chart {
    height: 3.7rem;
    min-height: 280px;
  }
}
</style>
