<template>
  <section class="device-monitor">
    <div class="device-monitor__toolbar">
      <div class="device-monitor__actions">
        <slot name="actions" />
      </div>
      <div class="device-monitor__time-buttons" role="group" aria-label="History range">
        <el-date-picker
          v-if="customSelected"
          v-model="customDates"
          class="device-monitor__date-range"
          type="datetimerange"
          format="YYYY-MM-DD HH:mm:ss"
          range-separator="To"
          start-placeholder="Select Start Date"
          end-placeholder="Select End Date"
          :default-time="defaultTime"
          :teleported="true"
        />
        <button
          type="button"
          :class="{ 'is-active': customSelected }"
          :aria-pressed="customSelected"
          @click="customSelected = true"
        >
          Custom
        </button>
        <button
          v-for="preset in timePresets"
          :key="preset.hours"
          type="button"
          :class="{ 'is-active': !customSelected && hours === preset.hours }"
          :aria-pressed="!customSelected && hours === preset.hours"
          @click="selectPreset(preset.hours)"
        >
          {{ preset.label }}
        </button>
      </div>
    </div>
    <span v-if="customRangeError" class="device-monitor__range-error" role="alert">{{
      customRangeError
    }}</span>
    <div class="device-monitor__scroll">
      <ul v-if="layout.states.length" class="device-monitor__states" aria-label="Device states">
        <li v-for="state in layout.states" :key="state.id">
          <span>{{ state.name }}:</span>
          <span
            class="device-monitor__state"
            :class="[`is-${state.tone}`, { 'is-dimmed': dimmed }]"
            >{{ state.value }}</span
          >
        </li>
      </ul>
      <div
        ref="grid"
        class="device-monitor__grid"
        :style="{ gridTemplateColumns: `repeat(${columns}, minmax(0,1fr))` }"
      >
        <template v-for="tile in layout.tiles" :key="tile.id">
          <article
            :data-metric-id="tile.id"
            class="device-monitor__tile vt-module-panel"
            :class="{
              'is-expanded': expanded.has(tile.id),
              'is-featured': featuredTileIds.includes(tile.id),
              'is-dimmed': dimmed,
            }"
            :style="
              expanded.has(tile.id)
                ? { gridColumn: `span ${span.columns}`, gridRow: `span ${span.rows}` }
                : undefined
            "
            :aria-label="tileName(tile)"
          >
            <header>
              <span
                class="device-monitor__title"
                :title="
                  footerMetric(tile).timestamp
                    ? `Sampled ${formatDeviceSample(footerMetric(tile).timestamp!)}`
                    : undefined
                "
              >
                <i aria-hidden="true"></i>
                <span>{{ tileName(tile) }}</span> </span
              ><el-button
                text
                circle
                :icon="expanded.has(tile.id) ? Close : TrendCharts"
                :disabled="!expanded.has(tile.id) && !chartMetrics(tile).length"
                :aria-label="`${expanded.has(tile.id) ? 'Close history for' : 'View history for'} ${tileName(tile)}`"
                :aria-pressed="expanded.has(tile.id)"
                :title="
                  chartMetrics(tile).length
                    ? expanded.has(tile.id)
                      ? 'Close history'
                      : 'View history'
                    : 'History requires numeric data'
                "
                @click="toggle(tile.id)"
              />
            </header>
            <dl v-if="tile.kind !== 'single'" class="device-monitor__phases">
              <div
                v-for="phase in tile.phases"
                :key="phase.id"
                :style="{ borderLeftColor: seriesColorFor(tile, phase) }"
              >
                <dt :title="phase.name">{{ phase.name }}</dt>
                <dd>
                  <strong>{{ phase.value }}</strong
                  ><small v-if="phase.unit">{{ phase.unit }}</small>
                </dd>
              </div>
            </dl>
            <div
              v-else
              class="device-monitor__reading"
              :class="{ 'device-monitor__reading--history': expanded.has(tile.id) }"
            >
              <strong :class="{ 'is-text': !chartable(tile.metric) }">{{
                tile.metric.value
              }}</strong
              ><small v-if="tile.metric.unit">{{ tile.metric.unit }}</small>
            </div>
            <MetricHistoryChart
              v-if="expanded.has(tile.id)"
              :instance-id="instanceId"
              :metric="lead(tile)"
              :phases="tile.kind !== 'single' ? chartMetrics(tile) : undefined"
              :hours="hours"
              :range="historyRange"
              :mock="mock"
            />
            <footer v-if="showFooter(footerMetric(tile))">
              <span
                v-if="
                  !dimmed &&
                  footerMetric(tile).quality !== 'fresh' &&
                  footerMetric(tile).quality !== 'missing'
                "
                >{{ qualityLabel(footerMetric(tile).quality) }}</span
              >
              <time v-if="footerMetric(tile).timestamp">{{
                formatSampleClock(footerMetric(tile).timestamp!)
              }}</time>
            </footer>
          </article>
        </template>
      </div>
      <el-empty
        v-if="!orderedMetrics.length"
        description="No measurements are defined for this device"
      />
    </div>
  </section>
</template>
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { useResizeObserver } from '@vueuse/core'
import { TrendCharts, Close } from '@element-plus/icons-vue'
import type { DeviceMetric } from '@/types/deviceCenter'
import { formatDeviceSample } from '@/utils/deviceDetail'
import { DATA_STALE_AFTER_MS, formatSampleClock, qualityLabel } from '@/utils/deviceCenter'
import {
  buildMonitorLayout,
  chartSpan,
  monitorColumns,
  type MonitorTile,
  tileMetrics,
  monitorSeriesColor,
} from '@/utils/deviceDetailPresentation'
import MetricHistoryChart from './MetricHistoryChart.vue'
const props = withDefaults(
  defineProps<{
    instanceId: number
    metrics: DeviceMetric[]
    mock: boolean
    featuredIds?: number[]
    /** Device-level sample time shown in the page header. */
    referenceTime?: number | null
    /** Page already explains that readings are not live (disconnected / outdated). */
    dimmed?: boolean
  }>(),
  { featuredIds: () => [], referenceTime: null, dimmed: false },
)
/** Tiles repeat the header time only when their own sample is notably different. */
function showFooter(metric: DeviceMetric) {
  if (metric.quality === 'unverified') return true
  if (!metric.timestamp) return false
  if (!props.referenceTime) return true
  return Math.abs(metric.timestamp - props.referenceTime) > DATA_STALE_AFTER_MS
}
const grid = ref<HTMLElement>()
const columns = ref(6)
const hours = ref(24)
const customSelected = ref(false)
const customDates = ref<[Date, Date] | null>(null)
const defaultTime: [Date, Date] = [new Date(2000, 0, 1, 0, 0, 0), new Date(2000, 0, 1, 23, 59, 59)]
const customRangeError = computed(() => {
  if (!customSelected.value || !customDates.value) return ''
  const start = customDates.value[0].getTime()
  const end = customDates.value[1].getTime()
  return Number.isFinite(start) && Number.isFinite(end) && end > start
    ? ''
    : 'End time must be later than start time.'
})
const historyRange = computed<[number, number] | null | undefined>(() => {
  if (!customSelected.value) return undefined
  if (!customDates.value || customRangeError.value) return null
  return [customDates.value[0].getTime(), customDates.value[1].getTime()]
})
function selectPreset(value: number) {
  hours.value = value
  customSelected.value = false
  customDates.value = null
}
const timePresets = [
  { label: '1 Hour', hours: 1 },
  { label: '6 Hour', hours: 6 },
  { label: '1 Day', hours: 24 },
  { label: '1 Week', hours: 168 },
  { label: '1 Month', hours: 720 },
]
const expanded = ref(new Set<number>())
const span = computed(() => chartSpan(columns.value))
const orderedMetrics = computed(() => props.metrics)
const layout = computed(() => buildMonitorLayout(orderedMetrics.value, props.featuredIds))
const lead = (tile: MonitorTile) => tileMetrics(tile)[0]
function footerMetric(tile: MonitorTile) {
  const members = tileMetrics(tile)
  return (
    members.find((metric) => metric.quality === 'unverified') ??
    members.reduce((oldest, metric) =>
      (metric.timestamp ?? Infinity) < (oldest.timestamp ?? Infinity) ? metric : oldest,
    )
  )
}
const tileName = (tile: MonitorTile) => (tile.kind === 'single' ? tile.metric.name : tile.name)
const chartMetrics = (tile: MonitorTile) => tileMetrics(tile).filter(chartable)
function seriesColorFor(tile: MonitorTile, metric: DeviceMetric) {
  const index = chartMetrics(tile).findIndex((item) => item.id === metric.id)
  return index < 0 ? 'var(--vt-text-secondary)' : monitorSeriesColor(index)
}
const featuredTileIds = computed(() =>
  layout.value.tiles
    .filter((tile) => tileMetrics(tile).some((metric) => props.featuredIds.includes(metric.id)))
    .map((tile) => tile.id),
)
function chartable(metric: DeviceMetric) {
  return !metric.available || Number.isFinite(Number(metric.value.replace(/,/g, '')))
}
let resizeFrame = 0
useResizeObserver(grid, (entries) => {
  const entry = entries[0]
  if (!entry) return
  const next = monitorColumns(
    entry.contentRect.width,
    parseFloat(getComputedStyle(document.documentElement).fontSize) || 100,
  )
  if (next === columns.value) return
  cancelAnimationFrame(resizeFrame)
  // Changing the observed grid inside the same notification can trigger a loop.
  resizeFrame = requestAnimationFrame(() => {
    columns.value = next
  })
})

let generation = 0
function nodes() {
  return [...(grid.value?.querySelectorAll<HTMLElement>('[data-metric-id]') ?? [])]
}
async function toggle(id: number) {
  const version = ++generation
  nodes().forEach((node) => node.getAnimations().forEach((animation) => animation.cancel()))
  const before = new Map(
    nodes().map((node) => [node.dataset.metricId, node.getBoundingClientRect()]),
  )
  const next = new Set(expanded.value)
  if (next.has(id)) next.delete(id)
  else next.add(id)
  expanded.value = next
  await nextTick()
  if (version !== generation) return
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches
  if (!reduced)
    nodes().forEach((node) => {
      const old = before.get(node.dataset.metricId),
        current = node.getBoundingClientRect()
      if (!old || !current.width || !current.height) return
      const dx = old.left - current.left,
        dy = old.top - current.top
      if (
        Math.abs(dx) < 1 &&
        Math.abs(dy) < 1 &&
        Math.abs(old.width - current.width) < 1 &&
        Math.abs(old.height - current.height) < 1
      )
        return
      node.animate(
        [
          {
            transformOrigin: 'top left',
            transform: `translate(${dx}px,${dy}px) scale(${old.width / current.width},${old.height / current.height})`,
          },
          { transformOrigin: 'top left', transform: 'none' },
        ],
        { duration: 300, easing: 'cubic-bezier(.2,.7,.2,1)' },
      )
    })
  if (next.has(id))
    grid.value
      ?.querySelector<HTMLElement>(`[data-metric-id="${id}"]`)
      ?.scrollIntoView({ block: 'nearest', behavior: reduced ? 'auto' : 'smooth' })
}
watch(
  [() => props.instanceId, () => featuredTileIds.value.join(',')],
  () => {
    expanded.value = new Set(featuredTileIds.value)
    generation++
  },
  { immediate: true },
)
onBeforeUnmount(() => {
  cancelAnimationFrame(resizeFrame)
  generation++
  nodes().forEach((node) => node.getAnimations().forEach((animation) => animation.cancel()))
})
</script>
<style scoped lang="scss">
.device-monitor {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  &__toolbar {
    display: flex;
    gap: 0.2rem;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    margin-bottom: 0.18rem;
    flex-shrink: 0;
  }
  &__time-buttons {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    max-width: 100%;
    button {
      min-height: 0.32rem;
      padding: 0 0.1rem;
      line-height: 0.32rem;
      font-size: var(--vt-font-size-sm);
      color: var(--vt-text-primary);
      background: transparent;
      border: 0;
      border-right: 0.01rem solid rgba(255, 255, 255, 0.2);
      cursor: pointer;
      &:last-child {
        border-right: 0;
      }
      &.is-active {
        background: rgba(255, 255, 255, 0.2);
      }
      &:focus-visible {
        outline: 0.02rem solid var(--vt-color-primary);
        outline-offset: -0.02rem;
      }
    }
  }
  &__date-range {
    width: 4.8rem;
    max-width: 100%;
    margin-right: 0.12rem;
  }
  &__range-error {
    flex-shrink: 0;
    margin-bottom: 0.12rem;
    color: var(--vt-color-danger);
    font-size: var(--vt-font-size-sm);
  }
  &__scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding-right: 0.06rem;
  }
  &__actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.2rem;
  }
  &__grid {
    display: grid;
    grid-auto-rows: minmax(max(1.5rem, 128px), auto);
    gap: 0.16rem;
    align-items: stretch;
  }
  &__tile {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    padding: 0.16rem;
    > header {
      display: flex;
      align-items: flex-start;
      justify-content: space-between;
      gap: 0.08rem;
      min-height: 0.28rem;
      .device-monitor__title {
        display: flex;
        align-items: flex-start;
        gap: 0.03rem;
        min-width: 0;
        color: var(--vt-text-primary);
        font-size: var(--vt-font-size-sm);
        font-weight: var(--vt-font-weight-bold);
        line-height: 1.35;
        > i {
          width: 0.16rem;
          height: 0.16rem;
          flex-shrink: 0;
          background: url('@/assets/images/home-topology/module-title.svg') center / cover no-repeat;
        }
        > span {
          min-width: 0;
          overflow-wrap: anywhere;
        }
      }
      .el-button {
        flex-shrink: 0;
        width: 0.28rem;
        height: 0.28rem;
        min-width: 24px;
        min-height: 24px;
        padding: 0;
        margin-top: -0.04rem;
        color: var(--vt-text-secondary);
        background: transparent;
        &:hover:not(.is-disabled) {
          color: var(--vt-text-primary);
          background: var(--vt-bg-muted);
        }
        &:focus-visible {
          outline: 2px solid var(--vt-color-primary);
          outline-offset: 2px;
        }
        &.is-disabled {
          background: transparent;
          opacity: 0.45;
        }
      }
    }
    > footer {
      display: flex;
      justify-content: space-between;
      gap: 0.08rem;
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-xs);
      flex-wrap: wrap;
      margin-top: 0.08rem;
      time {
        margin-left: auto;
      }
    }
    &.is-dimmed .device-monitor__reading strong {
      color: var(--vt-text-secondary);
    }
    &.is-expanded {
      padding: 0.2rem;
      > header .device-monitor__title {
        font-size: var(--vt-font-size-lg);
        line-height: 1.2;
        > i {
          width: 0.2rem;
          height: 0.2rem;
        }
      }
    }
  }
  &__reading {
    display: flex;
    align-items: baseline;
    gap: 0.06rem;
    min-width: 0;
    margin: auto 0;
    strong {
      font-size: 0.26rem;
      font-weight: 600;
      font-variant-numeric: tabular-nums;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }
    .is-text {
      font-size: var(--vt-font-size-md);
    }
    &--history {
      flex-shrink: 0;
      margin: 0.14rem 0 0.08rem;
      strong {
        font-size: 0.32rem;
      }
    }
    small {
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-xs);
    }
  }
  &__state {
    display: inline-flex;
    align-items: center;
    gap: 0.06rem;
    padding: 0.04rem 0.1rem;
    border-radius: 999px;
    border: 0.01rem solid color-mix(in srgb, currentColor 35%, transparent);
    background: color-mix(in srgb, currentColor 12%, transparent);
    font-size: var(--vt-font-size-base);
    font-weight: 600;
    &::before {
      content: '';
      width: 0.07rem;
      height: 0.07rem;
      border-radius: 50%;
      background: currentColor;
    }
    &.is-success {
      color: var(--vt-color-success);
    }
    &.is-warning {
      color: var(--vt-color-warning);
    }
    &.is-info {
      color: var(--vt-text-secondary);
    }
  }
  &__state.is-dimmed {
    opacity: 0.7;
  }
  &__states {
    display: flex;
    flex-wrap: wrap;
    gap: 0.08rem 0.24rem;
    margin: 0 0 0.16rem;
    padding: 0.1rem 0.16rem;
    list-style: none;
    border: 0.01rem solid var(--vt-border-color);
    border-radius: var(--vt-radius-sm);
    background: var(--vt-bg-glass);
    li {
      display: inline-flex;
      align-items: center;
      gap: 0.08rem;
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-sm);
    }
    .device-monitor__state {
      font-size: var(--vt-font-size-sm);
    }
  }
  &__phases {
    display: flex;
    flex-direction: column;
    gap: 0.06rem;
    margin: auto 0 0;
    > div {
      display: flex;
      align-items: baseline;
      gap: 0.12rem;
      min-width: 0;
      padding-left: 0.08rem;
      border-left: 0.02rem solid var(--vt-color-chart-pv);
      &:nth-child(2) {
        border-left-color: var(--vt-color-success);
      }
      &:nth-child(3) {
        border-left-color: var(--vt-color-warning);
      }
    }
    dt {
      flex: 1;
      min-width: 0;
      overflow: hidden;
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-xs);
      white-space: nowrap;
      text-overflow: ellipsis;
    }
    dd {
      flex-shrink: 0;
      margin: 0;
      white-space: nowrap;
    }
    strong {
      font-size: var(--vt-font-size-md);
      font-weight: 600;
      font-variant-numeric: tabular-nums;
    }
    small {
      margin-left: 0.03rem;
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-xs);
    }
    // Expanded: one compact row that doubles as the chart legend.
    .is-expanded & {
      flex-direction: row;
      flex-wrap: wrap;
      flex-shrink: 0;
      gap: 0.06rem 0.24rem;
      margin: 0.06rem 0 0.04rem;
      > div {
        flex: 0 1 auto;
      }
      dt {
        flex: 0 1 auto;
        max-width: 2.4rem;
      }
    }
  }
  .is-dimmed &__phases strong {
    color: var(--vt-text-secondary);
  }
}
@media (pointer: coarse) {
  .device-monitor__tile > header .el-button {
    min-width: 44px;
    min-height: 44px;
  }
}
</style>
