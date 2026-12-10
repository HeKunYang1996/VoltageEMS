<template>
  <section
    class="statistics-page statistics-page--history"
    aria-label="History analysis"
    :aria-busy="loading"
  >
    <ReportPeriodToolbar
      v-model:period="period"
      v-model:day="day"
      v-model:month="month"
      v-model:custom="custom"
    >
      <el-button :icon="Refresh" :loading="loading" @click="refresh">Refresh</el-button>
    </ReportPeriodToolbar>
    <div class="statistics-page__body">
      <div
        v-if="metadataError || historyError || pointError"
        class="statistics-page__feedback"
        role="alert"
      >
        {{
          metadataError
            ? 'Devices unavailable'
            : historyError
              ? 'History unavailable'
              : 'Some device points are unavailable'
        }}
        <el-button text @click="refresh">Retry</el-button>
      </div>
      <div v-if="limited" class="statistics-page__feedback" role="status">
        Record limit reached. Select a shorter period.
      </div>
      <div v-if="data && range" class="statistics-page__analysis">
        <aside class="statistics-page__point-picker vt-glass-panel">
          <h2>
            Measurements
            <span class="statistics-page__range">{{ selectedPoints.length }} selected</span>
          </h2>
          <div v-if="!availablePoints.length && !loading" class="statistics-page__empty">
            No measurements
          </div>
          <el-select
            v-model="group"
            aria-label="Comparison metric"
            class="statistics-page__metric-select"
          >
            <el-option
              v-for="item in groups"
              :key="item.id"
              :value="item.id"
              :label="item.label + (item.unit ? ' · ' + item.unit : '')"
            />
          </el-select>
          <div class="statistics-page__selection-actions">
            <el-button text @click="selectedIds = availablePoints.map((point) => point.id)"
              >Select all</el-button
            >
            <el-button text @click="selectedIds = []">Clear</el-button>
          </div>
          <div class="statistics-page__point-list">
            <label
              v-for="point in availablePoints"
              :key="point.id"
              class="statistics-page__point"
              :class="{ 'is-selected': selectedIds.includes(point.id) }"
              :style="{ '--series-color': point.color }"
            >
              <input
                v-model="selectedIds"
                type="checkbox"
                :value="point.id"
                :aria-label="point.device + ' ' + point.name"
              />
              <span
                ><strong>{{ point.device }}</strong
                ><small>{{ point.name }}{{ point.unit ? ' · ' + point.unit : '' }}</small></span
              >
            </label>
          </div>
        </aside>
        <div class="statistics-page__analysis-main">
          <section class="statistics-page__panel vt-glass-panel">
            <header class="statistics-page__panel-header">
              <h2>History comparison</h2>
              <div class="statistics-page__segments" role="group" aria-label="Analysis display">
                <button
                  :class="{ 'is-active': display === 'chart' }"
                  :aria-pressed="display === 'chart'"
                  @click="display = 'chart'"
                >
                  Chart</button
                ><button
                  :class="{ 'is-active': display === 'table' }"
                  :aria-pressed="display === 'table'"
                  @click="display = 'table'"
                >
                  Data table
                </button>
              </div>
            </header>
            <template v-if="selectedPoints.length">
              <div
                v-if="loading || !hasReadings"
                class="statistics-page__analysis-chart statistics-page__chart-empty"
              >
                {{ loading ? 'Loading…' : 'No history data' }}
              </div>
              <div v-else-if="display === 'chart'" class="statistics-page__analysis-chart">
                <StatisticsChart
                  :labels="chartLabels"
                  :tooltip-labels="data.hours.map((hour) => statisticsTooltipTime(hour))"
                  :series="chartSeries"
                  :unit="selectedGroup.unit"
                  :legend-left="64"
                  :grid-top="96"
                  description="Selected device history"
                />
              </div>
              <div v-else class="statistics-page__table-wrap statistics-page__history-readings">
                <el-table :data="historyRows" row-key="hour" height="100%" table-layout="fixed">
                  <el-table-column label="Time" min-width="180">
                    <template #default="{ row }">{{ statisticsTooltipTime(row.hour) }}</template>
                  </el-table-column>
                  <el-table-column
                    v-for="point in selectedPoints"
                    :key="point.id"
                    :label="point.device + ' · ' + point.name + (point.unit ? ' (' + point.unit + ')' : '')"
                    min-width="250"
                    align="right"
                  >
                    <template #default="{ row }">{{ statisticsNumber(point.values[row.index] ?? null) }}</template>
                  </el-table-column>
                </el-table>
              </div>
            </template>
            <div v-else class="statistics-page__empty">
              <h2>Select measurements to compare</h2>
            </div>
          </section>
          <section
            class="statistics-page__panel statistics-page__measurement-summary vt-glass-panel"
            aria-label="Measurement statistics"
          >
            <header class="statistics-page__panel-header">
              <h2>Measurement statistics</h2>
              <span
                class="statistics-page__range"
                title="Minimum and maximum use every sample; the average is time-weighted. The chart shows hourly peaks."
                >All samples · time-weighted average</span
              >
            </header>
            <div class="statistics-page__table-wrap statistics-page__summary-table-wrap">
              <el-table :data="measurementSummaries" row-key="id" height="100%" table-layout="fixed">
                <el-table-column label="Measurement" min-width="220">
                  <template #default="{ row: point }">
                    <span class="statistics-page__summary-name">
                      <i :style="{ background: point.color }" aria-hidden="true"></i>
                      <span>{{ point.device }}<small>{{ point.name }}</small></span>
                    </span>
                  </template>
                </el-table-column>
                <el-table-column label="Unit" min-width="80">
                  <template #default="{ row: point }">{{ point.unit || '—' }}</template>
                </el-table-column>
                <el-table-column label="Minimum" min-width="170">
                  <template #default="{ row: point }">
                    {{ loading ? '—' : statisticsNumber(point.minimum) }}
                    <small v-if="!loading && point.minimumTime !== null" class="statistics-page__extreme-time">
                      {{ statisticsTooltipTime(point.minimumTime) }}
                    </small>
                  </template>
                </el-table-column>
                <el-table-column label="Maximum" min-width="170">
                  <template #default="{ row: point }">
                    {{ loading ? '—' : statisticsNumber(point.maximum) }}
                    <small v-if="!loading && point.maximumTime !== null" class="statistics-page__extreme-time">
                      {{ statisticsTooltipTime(point.maximumTime) }}
                    </small>
                  </template>
                </el-table-column>
                <el-table-column label="Average" min-width="100">
                  <template #default="{ row: point }">{{ loading ? '—' : statisticsNumber(point.average) }}</template>
                </el-table-column>
                <template #empty>Select measurements to compare</template>
              </el-table>
            </div>
          </section>
        </div>
      </div>
      <div v-else class="statistics-page__empty vt-glass-panel">
        <h2>Select a period</h2>
        <p>Select a valid range (up to 93 days).</p>
      </div>
    </div>
  </section>
</template>
<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { Refresh } from '@element-plus/icons-vue'
import ReportPeriodToolbar from './ReportPeriodToolbar.vue'
import StatisticsChart from './StatisticsChart.vue'
import { useProductionStatistics } from '@/composables/useProductionStatistics'
import {
  COMPARISON_GROUPS,
  comparisonGroup,
  type ComparisonGroup,
} from '@/utils/statisticsComparison'
import {
  HOUR,
  pointHourlyPeaks,
  pointSampleSummary,
  statisticsDate,
  statisticsNumber,
  statisticsTime,
  statisticsTooltipTime,
} from '@/utils/productionStatistics'
const route = useRoute()
const selectedIds = ref<string[]>([])
const group = ref<ComparisonGroup>('power')
const savedSelections = new Map<ComparisonGroup, string[]>()
const {
  period,
  day,
  month,
  custom,
  range,
  points: definitions,
  series,
  data,
  loading,
  metadataError,
  historyError,
  pointError,
  limited,
  refresh,
} = useProductionStatistics(selectedIds)
const display = ref<'chart' | 'table'>('chart')
let initialized = false
watch(definitions, (points) => {
  if (!points.length) return
  if (!initialized) {
    const initial = points.find((point) => point.id === route.query.source)
    group.value = (initial && comparisonGroup(initial)) || comparisonGroup(points[0]!) || 'power'
    selectedIds.value = initial
      ? [initial.id]
      : points
          .filter((point) => comparisonGroup(point) === group.value)
          .slice(0, 3)
          .map((point) => point.id)
    initialized = true
  } else
    selectedIds.value = selectedIds.value.filter((id) => points.some((point) => point.id === id))
})
watch(group, (value, previous) => {
  savedSelections.set(
    previous,
    selectedIds.value.filter((id) =>
      definitions.value.some((point) => point.id === id && comparisonGroup(point) === previous),
    ),
  )
  if (
    selectedIds.value.length &&
    selectedIds.value.every((id) =>
      definitions.value.some((point) => point.id === id && comparisonGroup(point) === value),
    )
  )
    return
  selectedIds.value =
    savedSelections
      .get(value)
      ?.filter((id) =>
        definitions.value.some((point) => point.id === id && comparisonGroup(point) === value),
      ) ??
    definitions.value
      .filter((point) => comparisonGroup(point) === value)
      .slice(0, 3)
      .map((point) => point.id)
})
const groups = computed(() =>
  COMPARISON_GROUPS.filter((item) =>
    definitions.value.some((point) => comparisonGroup(point) === item.id),
  ),
)
const selectedGroup = computed(() => COMPARISON_GROUPS.find((item) => item.id === group.value)!)
const availablePoints = computed(() =>
  definitions.value.filter((point) => comparisonGroup(point) === group.value),
)
const selectedPoints = computed(() =>
  availablePoints.value
    .filter((point) => selectedIds.value.includes(point.id))
    .map((point) => ({
      ...point,
      ...pointHourlyPeaks(point, series.value, data.value?.hours ?? []),
    })),
)
const measurementSummaries = computed(() => {
  const current = range.value
  if (!current) return []
  const hours = data.value?.hours ?? []
  const end = Math.min(current.end, (hours[hours.length - 1] ?? current.start) + HOUR)
  return selectedPoints.value.map((point) => ({
    ...point,
    ...pointSampleSummary(point, series.value, current.start, end),
  }))
})
const hasReadings = computed(() =>
  selectedPoints.value.some((point) => point.values.some((value) => value !== null)),
)
const chartLabels = computed(
  () =>
    data.value?.hours.map(
      (ts) =>
        (data.value!.hours.length > 48 ? statisticsDate(ts).slice(5) + ' ' : '') +
        statisticsTime(ts),
    ) ?? [],
)
const chartSeries = computed(() =>
  selectedPoints.value.map((point) => ({
    name: point.device + ' · ' + point.name,
    data: point.values,
    color: point.color,
  })),
)
const historyRows = computed(() =>
  data.value?.hours.map((hour, index) => ({ hour, index })) ?? [],
)
</script>
<style scoped lang="scss">
@use '@/assets/styles/components/statistics-page';
</style>
