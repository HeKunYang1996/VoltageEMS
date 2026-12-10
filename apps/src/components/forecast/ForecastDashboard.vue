<template>
  <section class="forecast-dashboard" aria-labelledby="forecast-title">
    <header class="forecast-dashboard__header">
      <div>
        <div class="forecast-dashboard__title">
          <h1 id="forecast-title">Forecast</h1>
          <span v-if="refreshedAt" class="forecast-dashboard__stamp">{{
            formatTime(new Date(refreshedAt).toISOString())
          }}</span>
        </div>
        <p>PV generation and site demand, with actuals for comparison.</p>
      </div>
      <el-button :icon="Refresh" :loading="loading" @click="refresh">Refresh</el-button>
    </header>

    <el-alert v-if="error" :title="error" type="error" :closable="false" show-icon />

    <div v-if="summary" class="forecast-dashboard__summary">
      <article
        v-for="item in summaryCards"
        :key="item.key"
        class="forecast-dashboard__metric"
      >
        <span class="forecast-dashboard__metric-icon"
          ><el-icon><component :is="item.icon" /></el-icon
        ></span>
        <div>
          <span>{{ item.label }}</span>
          <div class="forecast-dashboard__metric-value">
            {{ item.value }}<small>{{ item.unit }}</small>
          </div>
          <p v-if="item.delta !== null" :class="item.delta >= 0 ? 'is-up' : 'is-down'">
            {{ item.delta >= 0 ? '▲' : '▼' }} {{ Math.abs(item.delta).toFixed(1) }}% vs yesterday
          </p>
        </div>
      </article>
    </div>

    <div class="forecast-dashboard__toolbar">
      <div class="forecast-dashboard__tabs" role="group" aria-label="Forecast view">
        <button
          :aria-pressed="view === 'forecast'"
          :class="{ 'is-active': view === 'forecast' }"
          @click="view = 'forecast'"
        >
          Next 24 hours
        </button>
        <button
          :aria-pressed="view === 'compare'"
          :class="{ 'is-active': view === 'compare' }"
          @click="view = 'compare'"
        >
          Compare with actuals
        </button>
      </div>
      <span v-if="forecastWindow" class="forecast-dashboard__range">
        {{ formatTime(forecastWindow.start) }} — {{ formatTime(forecastWindow.end) }}
      </span>
    </div>

    <div v-if="loading && !hasAnySeries" class="forecast-dashboard__empty">
      <span class="forecast-dashboard__empty-icon"
        ><el-icon><DataLine /></el-icon
      ></span>
      <h2>Loading forecast</h2>
      <p>The latest PV and load forecasts are being requested.</p>
    </div>

    <template v-else-if="hasAnySeries">
      <div class="forecast-dashboard__charts">
        <article v-for="item in targets" :key="item.key" class="forecast-dashboard__chart-card">
          <header>
            <div class="forecast-dashboard__chart-heading">
              <el-icon><component :is="item.icon" /></el-icon>
              <h2>{{ item.title }}</h2>
            </div>
            <div class="forecast-dashboard__legend">
              <span><i class="is-forecast"></i>Forecast</span
              ><span><i class="is-actual"></i>Actual</span>
            </div>
          </header>
          <ForecastPowerChart
            v-if="sections[item.key].length"
            :points="sections[item.key]"
            :time-zone="timeZone"
            :boundary="forecastWindow?.start"
            :description="item.title + ', hourly forecast and actual power in kW'"
          />
          <div v-else class="forecast-dashboard__chart-empty">
            {{ targetState(item.key).message || 'No forecast available for this target.' }}
          </div>
          <footer>
            <span>{{
              view === 'forecast'
                ? 'Dashed line: forecast · solid line: recorded actuals'
                : 'Forecast and actual values from the same target hour'
            }}</span>
            <span>{{ energy(item.key) }}</span>
          </footer>
        </article>
      </div>

      <section v-if="accuracy" class="forecast-dashboard__accuracy">
        <header>
          <h2>Model accuracy</h2>
          <p>Last {{ accuracy.period_days }} days, compared with recorded actuals.</p>
        </header>
        <table>
          <thead>
            <tr>
              <th scope="col">Target</th>
              <th scope="col">MAE (kW)</th>
              <th scope="col">MAPE (%)</th>
              <th scope="col">RMSE (kW)</th>
              <th scope="col">Samples</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="row in accuracyRows" :key="row.target">
              <th scope="row">{{ row.target }}</th>
              <td>{{ number(row.metrics.mae) }}</td>
              <td>{{ number(row.metrics.mape) }}</td>
              <td>{{ number(row.metrics.rmse) }}</td>
              <td>{{ row.metrics.sample_count }}</td>
            </tr>
          </tbody>
        </table>
      </section>

      <section
        v-if="view === 'compare'"
        class="forecast-dashboard__comparison"
        aria-labelledby="comparison-title"
      >
        <header>
          <div>
            <h2 id="comparison-title">Hourly comparison</h2>
            <p>
              Forecast and actual values from the same target hour. Missing readings remain
              unavailable.
            </p>
          </div>
          <label
            ><span class="forecast-dashboard__sr-only">Comparison type</span>
            <el-select v-model="comparisonTarget" aria-label="Comparison type">
              <el-option label="PV power" value="pv" /><el-option label="Load power" value="load" />
            </el-select>
          </label>
        </header>
        <div class="forecast-dashboard__table-wrap">
          <table>
            <thead>
              <tr>
                <th scope="col">Target hour ({{ timeZone }})</th>
                <th scope="col">Forecast (kW)</th>
                <th scope="col">Actual (kW)</th>
                <th scope="col">Actual − forecast (kW)</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="point in sections[comparisonTarget]" :key="point.ts">
                <th scope="row">{{ formatTime(point.ts) }}</th>
                <td>{{ power(point.predictedKw) }}</td>
                <td>{{ power(point.actualKw) }}</td>
                <td>
                  {{
                    point.actualKw == null || point.predictedKw == null
                      ? '—'
                      : signed(point.actualKw - point.predictedKw)
                  }}
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <footer>Values represent hourly mean power.</footer>
      </section>
    </template>

    <div v-else class="forecast-dashboard__empty">
      <span class="forecast-dashboard__empty-icon"
        ><el-icon><DataLine /></el-icon
      ></span>
      <h2>No forecast available</h2>
      <p>
        {{
          pv.message ||
          load.message ||
          'The forecast service returned no series. Check that predictions have been generated.'
        }}
      </p>
    </div>
  </section>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Clock, DataLine, Lightning, Refresh, Sunny } from '@element-plus/icons-vue'
import ForecastPowerChart from './ForecastPowerChart.vue'
import { useForecastData, type ForecastTarget } from '@/composables/useForecastData'
import { forecastEnergy, formatForecastTime, type ForecastChartPoint } from '@/utils/forecast'
import type { ForecastSummary } from '@/types/forecast'

const props = withDefaults(defineProps<{ contextKey?: string }>(), { contextKey: 'local' })
const {
  summary,
  accuracy,
  pv,
  load,
  chartPoints,
  window: forecastWindow,
  loading,
  error,
  refreshedAt,
  timeZone,
  refresh,
} = useForecastData()
const view = ref<'forecast' | 'compare'>('forecast')
const comparisonTarget = ref<ForecastTarget>('pv')
watch(
  () => props.contextKey,
  () => {
    view.value = 'forecast'
    comparisonTarget.value = 'pv'
    void refresh()
  },
)

const targets = [
  { key: 'pv' as const, icon: Sunny, title: 'PV power forecast' },
  { key: 'load' as const, icon: Lightning, title: 'Load power forecast' },
]
const targetState = (key: ForecastTarget) => (key === 'pv' ? pv.value : load.value)

/** The forecast view only shows the window the API actually returned. */
function sectionPoints(key: ForecastTarget): ForecastChartPoint[] {
  const all = chartPoints.value[key]
  if (view.value === 'compare' || !forecastWindow.value) return all
  const end = Date.parse(forecastWindow.value.end)
  return all.filter((point) => Date.parse(point.ts) < end)
}
const sections = computed<Record<ForecastTarget, ForecastChartPoint[]>>(() => ({
  pv: sectionPoints('pv'),
  load: sectionPoints('load'),
}))
const hasAnySeries = computed(() => pv.value.points.length > 0 || load.value.points.length > 0)

function percent(value: number | null | undefined): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null
}
const summaryCards = computed(() => {
  const data: ForecastSummary | null = summary.value
  if (!data) return []
  return [
    {
      key: 'pv',
      icon: Sunny,
      label: 'Forecast PV generation',
      value: number(data.total_pv_generation),
      unit: 'kWh',
      delta: percent(data.pv_generation_vs_yesterday_pct),
    },
    {
      key: 'load',
      icon: Lightning,
      label: 'Forecast load',
      value: number(data.total_load),
      unit: 'kWh',
      delta: percent(data.load_vs_yesterday_pct),
    },
    {
      key: 'self',
      icon: Clock,
      label: 'Self-consumption',
      value: number(data.self_consumption_ratio),
      unit: '%',
      delta: percent(data.self_consumption_vs_yesterday_pct),
    },
    {
      key: 'net',
      icon: DataLine,
      label: 'Net power',
      value: number(data.net_power),
      unit: 'kW',
      delta: percent(data.net_power_vs_yesterday_pct),
    },
  ]
})
const accuracyRows = computed(() =>
  accuracy.value
    ? [
        { target: 'PV', metrics: accuracy.value.pv },
        { target: 'Load', metrics: accuracy.value.load },
      ]
    : [],
)

function formatTime(value: string) {
  return formatForecastTime(value, timeZone)
}
function number(value: number | null | undefined) {
  return typeof value === 'number' && Number.isFinite(value)
    ? value.toLocaleString('en-US', { maximumFractionDigits: 1 })
    : '—'
}
function power(value: number | null) {
  return value == null ? '—' : value.toFixed(1)
}
function signed(value: number) {
  return (value > 0 ? '+' : '') + value.toFixed(1)
}
function energy(target: ForecastTarget) {
  const state = targetState(target)
  if (!state.window) return 'Energy unavailable'
  const value = forecastEnergy(
    state.points,
    state.window.start,
    state.window.end,
    state.window.intervalMinutes,
  )
  return value == null ? 'Energy unavailable' : `Window total ${value.toFixed(1)} kWh`
}
</script>

<style scoped lang="scss">
.forecast-dashboard {
  color: var(--vt-text-primary);
  font-family: var(--vt-font-family-base, Arimo, sans-serif);
  height: 100%;
  min-height: 0;
  overflow: auto;
  padding: 0.04rem 0.04rem 0.18rem;
  display: flex;
  flex-direction: column;
  gap: 0.16rem;
  > * {
    flex-shrink: 0;
  }
  h1,
  h2,
  p,
  dl,
  dd {
    margin: 0;
  }
  h1 {
    font-size: clamp(21px, 0.25rem, 27px);
    font-weight: 600;
  }
  h2 {
    font-size: clamp(14px, 0.16rem, 18px);
    font-weight: 600;
  }
  p {
    color: var(--vt-text-secondary);
    font-size: clamp(12px, 0.13rem, 15px);
    line-height: 1.5;
  }
  button:focus-visible {
    outline: 2px solid var(--vt-color-primary);
    outline-offset: 3px;
  }
  &__header,
  &__title,
  &__run-title,
  &__toolbar,
  &__legend,
  &__chart-heading {
    display: flex;
    align-items: center;
    gap: 0.12rem;
  }
  &__header {
    justify-content: space-between;
    gap: 0.2rem;
  }
  &__header > div > p {
    margin-top: 0.05rem;
  }
  &__stamp {
    color: var(--vt-text-secondary);
    font-size: clamp(11px, 0.11rem, 13px);
    font-variant-numeric: tabular-nums;
  }
  &__toolbar {
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 0.1rem;
  }
  &__tabs {
    display: inline-flex;
    padding: 0.03rem;
    background: var(--vt-bg-muted);
    border: 1px solid var(--vt-border-color);
    border-radius: 0.04rem;
    button {
      border: 0;
      border-radius: 0.02rem;
      background: transparent;
      color: var(--vt-text-secondary);
      padding: 0.09rem 0.14rem;
      font: inherit;
      font-size: clamp(12px, 0.13rem, 15px);
      cursor: pointer;
      &:hover {
        color: var(--vt-text-primary);
        background: color-mix(in srgb, var(--vt-bg-page) 55%, transparent);
      }
      &.is-active {
        color: var(--vt-color-primary);
        background: var(--vt-bg-page);
      }
    }
  }
  &__range {
    font-size: clamp(12px, 0.12rem, 14px);
    color: var(--vt-text-secondary);
  }
  &__summary {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 0.16rem;
  }
  &__metric {
    display: flex;
    align-items: flex-start;
    gap: 0.14rem;
    padding: 0.2rem;
    border: 1px solid var(--vt-border-color);
    border-radius: 0.04rem;
    background: var(--vt-bg-glass);
    > div > span {
      font-size: clamp(12px, 0.13rem, 15px);
      color: var(--vt-text-secondary);
    }
    p {
      font-size: clamp(11px, 0.11rem, 13px);
      margin-top: 0.07rem;
      &.is-up {
        color: var(--vt-color-success);
      }
      &.is-down {
        color: var(--vt-color-warning);
      }
    }
  }
  &__metric-icon {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 0.36rem;
    height: 0.36rem;
    flex-shrink: 0;
    color: var(--vt-color-primary);
    background: color-mix(in srgb, var(--vt-color-primary) 12%, transparent);
    font-size: 0.21rem;
    border-radius: 0.04rem;
  }
  &__metric-value {
    display: flex;
    gap: 0.08rem;
    align-items: baseline;
    margin-top: 0.11rem;
    font-size: clamp(24px, 0.28rem, 30px);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    line-height: 1;
    small {
      color: var(--vt-text-secondary);
      font-size: clamp(12px, 0.13rem, 15px);
      font-weight: 400;
    }
  }
  &__charts {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 0.16rem;
  }
  &__chart-card {
    min-width: 0;
    border: 1px solid var(--vt-border-color);
    border-radius: 0.04rem;
    background: var(--vt-bg-glass);
    > header {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 0.12rem;
      padding: 0.17rem 0.18rem 0;
      flex-wrap: wrap;
    }
    > footer {
      display: flex;
      justify-content: space-between;
      gap: 0.1rem;
      flex-wrap: wrap;
      border-top: 1px solid var(--vt-border-color-soft);
      padding: 0.1rem 0.16rem;
      font-size: clamp(11px, 0.11rem, 13px);
      color: var(--vt-text-secondary);
    }
  }
  &__chart-empty {
    display: flex;
    align-items: center;
    justify-content: center;
    min-height: 2.55rem;
    padding: 0.2rem;
    color: var(--vt-text-secondary);
    font-size: clamp(12px, 0.12rem, 14px);
    text-align: center;
  }
  &__chart-heading {
    gap: 0.08rem;
    .el-icon {
      color: var(--vt-color-primary);
      font-size: 0.19rem;
    }
  }
  &__legend {
    gap: 0.13rem;
    font-size: clamp(11px, 0.11rem, 13px);
    color: var(--vt-text-secondary);
    span {
      display: flex;
      align-items: center;
      gap: 0.06rem;
    }
    i {
      display: inline-block;
      width: 0.16rem;
      border-top: 2px solid var(--vt-color-chart-pv);
    }
    i.is-forecast {
      border-top-style: dashed;
      border-top-color: var(--vt-color-warning);
    }
  }
  &__accuracy,
  &__comparison {
    min-width: 0;
    border: 1px solid var(--vt-border-color);
    border-radius: 0.04rem;
    background: var(--vt-bg-glass);
    > header {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 0.16rem;
      padding: 0.18rem;
      p {
        margin-top: 0.06rem;
        font-size: clamp(12px, 0.12rem, 14px);
      }
      :deep(.el-select) {
        width: 1.5rem;
      }
    }
    > footer {
      padding: 0.12rem 0.18rem;
      color: var(--vt-text-secondary);
      font-size: clamp(11px, 0.11rem, 13px);
    }
    table {
      width: 100%;
      border-collapse: collapse;
      font-size: clamp(12px, 0.12rem, 14px);
      text-align: left;
      font-variant-numeric: tabular-nums;
    }
    th,
    td {
      padding: 0.11rem 0.18rem;
      border-bottom: 1px solid var(--vt-border-color-soft);
      white-space: nowrap;
      font-weight: 400;
    }
    thead {
      color: var(--vt-text-secondary);
    }
    tbody th {
      color: var(--vt-text-primary);
    }
    td {
      text-align: right;
    }
    thead th:not(:first-child) {
      text-align: right;
    }
  }
  &__table-wrap {
    overflow: auto;
    max-height: 3rem;
    table {
      min-width: 600px;
    }
  }
  &__empty {
    text-align: center;
    padding: 0.65rem 0.2rem;
    border: 1px solid var(--vt-border-color);
    background: var(--vt-bg-glass);
    border-radius: 0.04rem;
    > p {
      margin: 0.12rem auto 0;
      max-width: 4rem;
    }
    h2 {
      margin-top: 0.16rem;
      font-size: clamp(18px, 0.2rem, 22px);
    }
  }
  &__empty-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 0.6rem;
    height: 0.6rem;
    border: 1px solid var(--vt-border-color-strong);
    border-radius: 50%;
    color: var(--vt-color-primary);
    font-size: 0.28rem;
  }
  &__sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
}
@media (max-width: 1200px) {
  .forecast-dashboard {
    &__summary {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
}
@media (max-width: 850px) {
  .forecast-dashboard {
    &__header {
      align-items: flex-start;
      flex-wrap: wrap;
    }
    &__charts {
      grid-template-columns: minmax(0, 1fr);
    }
    &__range {
      font-size: clamp(11px, 0.11rem, 13px);
    }
  }
}
@media (max-width: 550px) {
  .forecast-dashboard {
    &__summary {
      grid-template-columns: minmax(0, 1fr);
    }
    &__comparison > header {
      flex-wrap: wrap;
    }
  }
}
</style>
