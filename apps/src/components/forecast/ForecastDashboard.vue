<template>
  <section class="forecast-dashboard" aria-labelledby="forecast-title">
    <header class="forecast-dashboard__header">
      <div>
        <div class="forecast-dashboard__title">
          <h1 id="forecast-title">Forecast</h1>
          <span class="forecast-dashboard__preview">Demo preview</span>
        </div>
        <p>PV generation and site demand, with actuals for comparison.</p>
      </div>
      <label class="forecast-dashboard__scenario">
        <span>Preview state</span>
        <el-select v-model="scenario" aria-label="Preview state">
          <el-option label="Ready" value="ready" />
          <el-option label="Collecting history" value="collecting" />
          <el-option label="Generation failed" value="failed" />
          <el-option label="Result expired" value="expired" />
          <el-option label="Offline" value="offline" />
        </el-select>
      </label>
    </header>

    <div class="forecast-dashboard__run" :class="'is-' + scenario" role="status">
      <div class="forecast-dashboard__run-title">
        <el-icon><component :is="state.icon" /></el-icon>
        <div>
          <strong>{{ state.title }}</strong>
          <p>{{ state.description }}</p>
        </div>
      </div>
      <dl v-if="hasResult" class="forecast-dashboard__metadata">
        <div>
          <dt>Displayed batch generated</dt>
          <dd>{{ formatTime(result.generatedAt) }}</dd>
        </div>
        <div>
          <dt>Sample time zone</dt>
          <dd>{{ preview.timeZone }}</dd>
        </div>
        <div>
          <dt>Resolution</dt>
          <dd>1 hour</dd>
        </div>
      </dl>
    </div>

    <div class="forecast-dashboard__toolbar">
      <div class="forecast-dashboard__tabs" role="group" aria-label="Forecast view">
        <button
          :aria-pressed="view === 'forecast'"
          :class="{ 'is-active': view === 'forecast' }"
          @click="view = 'forecast'"
        >
          {{ scenario === 'expired' ? 'Saved forecast' : 'Next 24 hours' }}
        </button>
        <button
          :aria-pressed="view === 'compare'"
          :class="{ 'is-active': view === 'compare' }"
          @click="view = 'compare'"
        >
          Compare with actuals
        </button>
      </div>
      <span v-if="hasResult" class="forecast-dashboard__range">
        {{ formatTime(result.start) }} — {{ formatTime(result.end) }}
      </span>
    </div>

    <template v-if="hasResult">
      <div class="forecast-dashboard__summary">
        <article v-for="item in targets" :key="item.key" class="forecast-dashboard__metric">
          <span class="forecast-dashboard__metric-icon"
            ><el-icon><component :is="item.icon" /></el-icon
          ></span>
          <div>
            <span>{{ item.summary }}</span>
            <div class="forecast-dashboard__metric-value">
              {{ energy(item.key) }}<small>kWh</small>
            </div>
            <p>
              {{
                !isReference
                  ? 'Forecast over the displayed 24-hour window'
                  : 'Original forecast for the comparison window'
              }}
            </p>
          </div>
        </article>
        <div class="forecast-dashboard__context">
          <el-icon><Clock /></el-icon>
          <div>
            <strong>{{
              !isReference ? 'Looking ahead' : 'Reviewing the original forecast'
            }}</strong>
            <p>
              {{
                !isReference
                  ? 'Hourly power forecasts. Recent actuals provide context before the time marker.'
                  : 'A saved sample batch, compared with the actuals recorded afterward.'
              }}
            </p>
          </div>
        </div>
      </div>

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
            :points="chartPoints(item.key)"
            :time-zone="preview.timeZone"
            :boundary="view === 'forecast' && scenario !== 'expired' ? preview.now : undefined"
            :description="item.title + ', sample hourly forecast and actual power in kW'"
          />
          <footer>
            <span>{{
              view === 'forecast' && scenario !== 'expired'
                ? 'Includes 6 hours of recent actuals'
                : 'Original batch: ' + formatTime(result.generatedAt)
            }}</span>
            <span>{{
              view === 'forecast'
                ? 'Dashed line: forecast'
                : actualCount(item.key) + ' of 24 actual readings available'
            }}</span>
          </footer>
        </article>
      </div>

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
                <th scope="col">Target hour ({{ preview.timeZone }})</th>
                <th scope="col">Forecast (kW)</th>
                <th scope="col">Actual (kW)</th>
                <th scope="col">Actual − forecast (kW)</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="point in comparisonRows" :key="point.ts">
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
        <footer>Sample batch · {{ result.id }} · Values represent hourly mean power.</footer>
      </section>
    </template>

    <div v-else class="forecast-dashboard__empty">
      <span class="forecast-dashboard__empty-icon"
        ><el-icon><DataLine /></el-icon
      ></span>
      <h2>Building the first forecast</h2>
      <p>PV and load forecasts will appear when enough hourly history is available.</p>
      <div class="forecast-dashboard__progress-label">
        <span>Sample history collected</span><strong>168 / 336 hours</strong>
      </div>
      <progress :value="168" :max="336" aria-label="Sample history collected">50%</progress>
      <p class="forecast-dashboard__empty-note">
        History completeness is checked before a forecast is generated.
      </p>
    </div>
  </section>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import {
  CircleCheck,
  Clock,
  Connection,
  DataLine,
  Lightning,
  Sunny,
  WarningFilled,
} from '@element-plus/icons-vue'
import ForecastPowerChart from './ForecastPowerChart.vue'
import {
  createForecastPreview,
  forecastEnergy,
  formatForecastTime,
  type ForecastScenario,
  type ForecastTarget,
} from '@/utils/forecastPreview'

const props = withDefaults(defineProps<{ contextKey?: string }>(), { contextKey: 'local' })
const preview = createForecastPreview()
const scenario = ref<ForecastScenario>('ready')
const view = ref<'forecast' | 'compare'>('forecast')
const comparisonTarget = ref<ForecastTarget>('pv')
watch(
  () => props.contextKey,
  () => {
    scenario.value = 'ready'
    view.value = 'forecast'
    comparisonTarget.value = 'pv'
  },
)
const hasResult = computed(() => scenario.value !== 'collecting')
const isReference = computed(() => view.value === 'compare' || scenario.value === 'expired')
const result = computed(() => (isReference.value ? preview.previous : preview.current))
const targets = [
  {
    key: 'pv' as const,
    icon: Sunny,
    title: 'PV power forecast',
    summary: 'Forecast PV generation',
  },
  {
    key: 'load' as const,
    icon: Lightning,
    title: 'Load power forecast',
    summary: 'Forecast load consumption',
  },
]
const state = computed(
  () =>
    ({
      ready: {
        title: 'Forecast ready',
        description:
          view.value === 'forecast'
            ? 'A complete sample forecast for the next 24 hours.'
            : 'Comparing a saved sample forecast with subsequent actual readings.',
        icon: CircleCheck,
      },
      collecting: {
        title: 'Collecting history',
        description: 'The first forecast is waiting for enough usable historical data.',
        icon: Clock,
      },
      failed: {
        title: 'Latest generation failed',
        description:
          'The weather request failed in this sample. The last successful forecast is still shown.',
        icon: WarningFilled,
      },
      expired: {
        title: 'Forecast expired',
        description:
          'No current forecast is available. The previous sample batch is shown for reference.',
        icon: WarningFilled,
      },
      offline: {
        title: 'Offline · saved forecast',
        description: 'Showing a saved sample result. Reconnect to check for a newer forecast.',
        icon: Connection,
      },
    })[scenario.value],
)
const comparisonRows = computed(() => result.value.series[comparisonTarget.value])
function formatTime(value: string) {
  return formatForecastTime(value, preview.timeZone)
}
function power(value: number | null) {
  return value == null ? '—' : value.toFixed(1)
}
function signed(value: number) {
  return (value > 0 ? '+' : '') + value.toFixed(1)
}
function energy(target: ForecastTarget) {
  const batch = result.value
  const value = forecastEnergy(batch.series[target], batch.start, batch.end, batch.intervalMinutes)
  return value == null
    ? '—'
    : value.toLocaleString('en-US', { maximumFractionDigits: 1, minimumFractionDigits: 1 })
}
function actualCount(target: ForecastTarget) {
  return result.value.series[target].filter((point) => point.actualKw != null).length
}
function chartPoints(target: ForecastTarget) {
  if (view.value === 'compare' || scenario.value === 'expired') return result.value.series[target]
  const recent = preview.previous.series[target]
    .slice(-6)
    .map((point) => ({ ...point, predictedKw: null }))
  return [...recent, ...result.value.series[target]]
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
  button {
    font: inherit;
    cursor: pointer;
  }
  button:focus-visible {
    outline: 2px solid #69cbff;
    outline-offset: 3px;
  }
  &__header,
  &__title,
  &__scenario,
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
  &__preview {
    font-size: clamp(12px, 0.12rem, 14px);
    padding: 0.04rem 0.08rem;
    color: #ffc58c;
    background: rgba(255, 135, 51, 0.12);
    border: 1px solid rgba(255, 135, 51, 0.3);
    border-radius: 0.04rem;
  }
  &__scenario {
    font-size: clamp(12px, 0.12rem, 14px);
    color: var(--vt-text-secondary);
    flex-shrink: 0;
    :deep(.el-select) {
      width: 1.85rem;
    }
  }
  &__notice {
    display: flex;
    align-items: center;
    gap: 0.08rem;
    color: var(--vt-text-secondary);
    font-size: clamp(12px, 0.12rem, 14px);
  }
  &__run {
    padding: 0.16rem 0.18rem;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.2rem;
    background: rgba(23, 35, 61, 0.38);
    border: 1px solid var(--vt-border-color);
    border-left: 3px solid #6ac161;
    border-radius: 0.04rem;
  }
  &__run.is-failed,
  &__run.is-expired {
    border-left-color: #faad14;
  }
  &__run.is-offline,
  &__run.is-collecting {
    border-left-color: #69cbff;
  }
  &__run-title > .el-icon {
    color: #6ac161;
    font-size: 0.23rem;
    flex-shrink: 0;
  }
  &__run.is-failed &__run-title > .el-icon,
  &__run.is-expired &__run-title > .el-icon {
    color: #faad14;
  }
  &__run.is-offline &__run-title > .el-icon,
  &__run.is-collecting &__run-title > .el-icon {
    color: #69cbff;
  }
  &__run-title strong {
    font-size: clamp(13px, 0.14rem, 16px);
    font-weight: 600;
  }
  &__run-title p {
    margin-top: 0.04rem;
    max-width: 4.4rem;
    font-size: clamp(12px, 0.12rem, 14px);
  }
  &__metadata {
    display: flex;
    align-items: flex-start;
    gap: 0.24rem;
    flex-shrink: 0;
    dt {
      color: var(--vt-text-secondary);
      font-size: clamp(11px, 0.11rem, 13px);
      margin-bottom: 0.07rem;
    }
    dd {
      font-size: clamp(12px, 0.12rem, 14px);
      white-space: nowrap;
    }
  }
  &__toolbar {
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 0.1rem;
  }
  &__tabs {
    display: inline-flex;
    padding: 0.03rem;
    background: rgba(23, 35, 61, 0.4);
    border: 1px solid var(--vt-border-color);
    border-radius: 0.04rem;
    button {
      border: 0;
      border-radius: 0.02rem;
      background: transparent;
      color: var(--vt-text-secondary);
      padding: 0.09rem 0.14rem;
      font-size: clamp(12px, 0.13rem, 15px);
    }
    button:hover {
      color: white;
      background: rgba(255, 255, 255, 0.06);
    }
    button.is-active {
      color: white;
      background: #b94c00;
    }
  }
  &__range {
    font-size: clamp(12px, 0.12rem, 14px);
    color: var(--vt-text-secondary);
  }
  &__summary {
    display: grid;
    grid-template-columns: 1fr 1fr 0.9fr;
    gap: 0.16rem;
  }
  &__metric {
    display: flex;
    align-items: flex-start;
    gap: 0.14rem;
    padding: 0.2rem;
    border: 1px solid var(--vt-border-color);
    border-radius: 0.04rem;
    background: rgba(58, 82, 121, 0.2);
    > div > span {
      font-size: clamp(12px, 0.13rem, 15px);
      color: var(--vt-text-regular);
    }
    p {
      font-size: clamp(11px, 0.11rem, 13px);
      margin-top: 0.07rem;
    }
  }
  &__metric-icon {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 0.36rem;
    height: 0.36rem;
    flex-shrink: 0;
    color: #ffc58c;
    background: rgba(255, 135, 51, 0.12);
    font-size: 0.21rem;
    border-radius: 0.04rem;
  }
  &__metric-value {
    display: flex;
    gap: 0.08rem;
    align-items: baseline;
    margin-top: 0.11rem;
    font-size: clamp(26px, 0.3rem, 32px);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    line-height: 1;
    small {
      color: var(--vt-text-secondary);
      font-size: clamp(12px, 0.13rem, 15px);
      font-weight: 400;
    }
  }
  &__context {
    display: flex;
    align-items: flex-start;
    gap: 0.12rem;
    padding: 0.2rem 0.08rem;
    > .el-icon {
      color: #a6b6d2;
      font-size: 0.18rem;
      margin-top: 0.02rem;
      flex-shrink: 0;
    }
    strong {
      font-size: clamp(12px, 0.13rem, 15px);
      font-weight: 500;
    }
    p {
      margin-top: 0.08rem;
      max-width: 2.8rem;
      font-size: clamp(12px, 0.12rem, 14px);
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
    background: rgba(23, 35, 61, 0.22);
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
      border-top: 1px solid rgba(148, 166, 197, 0.15);
      padding: 0.1rem 0.16rem;
      font-size: clamp(11px, 0.11rem, 13px);
      color: var(--vt-text-secondary);
    }
  }
  &__chart-heading {
    gap: 0.08rem;
    .el-icon {
      color: #ffc58c;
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
      border-top: 2px solid #69cbff;
    }
    i.is-forecast {
      border-top-style: dashed;
      border-top-color: #ff8733;
    }
  }
  &__comparison {
    min-width: 0;
    border: 1px solid var(--vt-border-color);
    border-radius: 0.04rem;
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
  }
  &__table-wrap {
    overflow: auto;
    max-height: 3rem;
    table {
      width: 100%;
      min-width: 600px;
      border-collapse: collapse;
      font-size: clamp(12px, 0.12rem, 14px);
      text-align: left;
      font-variant-numeric: tabular-nums;
    }
    th,
    td {
      padding: 0.11rem 0.18rem;
      border-bottom: 1px solid rgba(148, 166, 197, 0.12);
      white-space: nowrap;
    }
    th {
      font-weight: 400;
    }
    thead {
      position: sticky;
      top: 0;
      background: #293b5d;
      z-index: 1;
      color: var(--vt-text-secondary);
    }
    td {
      text-align: right;
    }
    thead th:not(:first-child) {
      text-align: right;
    }
    tbody tr:hover {
      background: rgba(255, 255, 255, 0.04);
    }
  }
  &__empty {
    text-align: center;
    padding: 0.65rem 0.2rem;
    border: 1px solid var(--vt-border-color);
    background: rgba(23, 35, 61, 0.2);
    border-radius: 0.04rem;
    > p {
      margin: 0.12rem auto 0;
      max-width: 4rem;
    }
    h2 {
      margin-top: 0.16rem;
      font-size: clamp(18px, 0.2rem, 22px);
    }
    progress {
      display: block;
      width: min(3.6rem, 100%);
      height: 0.07rem;
      margin: 0.1rem auto;
      border: 0;
      border-radius: 0.05rem;
      overflow: hidden;
      background: #364968;
      &::-webkit-progress-bar {
        background: #364968;
      }
      &::-webkit-progress-value {
        background: #69cbff;
      }
      &::-moz-progress-bar {
        background: #69cbff;
      }
    }
  }
  &__empty-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 0.6rem;
    height: 0.6rem;
    border: 1px solid #53688b;
    border-radius: 50%;
    color: #69cbff;
    font-size: 0.28rem;
  }
  &__progress-label {
    width: min(3.6rem, 100%);
    margin: 0.3rem auto 0;
    display: flex;
    justify-content: space-between;
    gap: 0.1rem;
    font-size: clamp(12px, 0.12rem, 14px);
    color: var(--vt-text-secondary);
    strong {
      color: white;
      font-weight: 400;
    }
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
    &__run {
      flex-wrap: wrap;
    }
    &__metadata {
      flex-wrap: wrap;
      gap: 0.18rem;
    }
    &__summary {
      grid-template-columns: 1fr 1fr;
    }
    &__context {
      display: none;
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
    &__metadata {
      flex-direction: column;
    }
    &__comparison > header {
      flex-wrap: wrap;
    }
  }
}
</style>
