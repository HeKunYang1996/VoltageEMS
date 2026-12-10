<template>
  <section class="device-topology">
    <ul class="device-topology__legend" aria-label="Connection legend">
      <li class="is-connected"><i aria-hidden="true" />Connected</li>
      <li class="is-partial"><i aria-hidden="true" />Partially connected</li>
      <li class="is-disconnected"><i aria-hidden="true" />Disconnected</li>
    </ul>
    <div class="device-topology__zoom" aria-label="Topology zoom controls">
      <el-button :icon="ZoomOut" circle aria-label="Zoom out" @click="zoomBy(0.85)" />
      <el-button :icon="ZoomIn" circle aria-label="Zoom in" @click="zoomBy(1.18)" />
      <el-button :icon="FullScreen" circle aria-label="Fit to canvas" @click="zoomToFit" />
    </div>
    <div
      ref="canvas"
      class="device-topology__canvas"
      :class="{ 'is-panning': panning }"
      @pointerdown="startPan"
      @pointermove="movePan"
      @pointerup="endPan"
      @pointercancel="endPan"
      @wheel="wheelZoom"
    >
      <div
        v-if="devices.length"
        class="device-topology__stage"
        :style="{
          width: `${graphSize.width}px`,
          height: `${graphSize.height}px`,
          transform: `scale(${zoom})`,
          transformOrigin: '0 0',
        }"
      >
        <svg
          class="device-topology__edges"
          :width="graphSize.width"
          :height="graphSize.height"
          aria-hidden="true"
        >
          <path
            v-for="edge in relations"
            :key="`${edge.source}-${edge.target}`"
            :d="edgePath(edge)"
          />
        </svg>
        <article
          v-for="device in devices"
          :key="device.instance_id"
          class="device-topology__node"
          role="link"
          tabindex="0"
          :aria-label="`View ${device.instance_name} details`"
          @click="openDetail(device)"
          @keydown.enter.prevent="openDetail(device)"
          @pointermove="moveHighlight"
          @pointerleave="clearHighlight"
          :class="{
            [`is-${device.connectionState.status}`]: true,
            'is-muted': !matchingIds.includes(device.instance_id),
            'is-clickable': true,
          }"
          :style="{
            left: `${positions[device.instance_id]?.x ?? 0}px`,
            top: `${positions[device.instance_id]?.y ?? 0}px`,
            height: `${NODE_H}px`,
          }"
        >
          <div class="device-topology__head">
            <DeviceGlyph :kind="device.kind" :product-name="device.product_name" />
            <div class="device-topology__title">
              <strong>{{ device.instance_name }}</strong>
              <span>{{ device.typeLabel }}</span>
            </div>
          </div>
          <ul class="device-topology__metrics">
            <li v-for="metric in device.metrics.slice(0, 3)" :key="metric.id">
              <span>{{ metric.name }}</span>
              <strong
                >{{ metric.value }}<small v-if="metric.unit"> {{ metric.unit }}</small></strong
              >
            </li>
            <li v-if="!device.metrics.length" class="device-topology__metrics-empty">
              No overview data
            </li>
          </ul>
          <div class="device-topology__footer">
            <span
              class="device-topology__updated"
              :class="{ 'is-stale': device.quality === 'stale' }"
              :title="
                device.updatedAt
                  ? `Oldest overview sample: ${new Date(device.updatedAt).toLocaleString()}`
                  : 'Source timestamp unavailable'
              "
              >{{ device.updatedAt ? formatSampleClock(device.updatedAt) : 'No data'
              }}<em v-if="device.quality === 'stale'">Outdated</em></span
            >
            <span class="device-topology__status" :class="`is-${device.connectionState.status}`"
              ><i aria-hidden="true" />{{ device.connectionState.text }}</span
            >
          </div>
        </article>
      </div>
      <el-empty v-else description="No devices in the saved topology" />
    </div>
  </section>
</template>

<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { useResizeObserver } from '@vueuse/core'
import { ZoomIn, ZoomOut, FullScreen } from '@element-plus/icons-vue'
import type { DeviceOverview, DeviceRelation } from '@/types/deviceCenter'
import { formatSampleClock } from '@/utils/deviceCenter'
import { layoutDeviceTopology } from '@/utils/topologyLayout'
import DeviceGlyph from './DeviceGlyph.vue'

const props = defineProps<{
  devices: DeviceOverview[]
  relations: DeviceRelation[]
  matchingIds: number[]
}>()
const emit = defineEmits<{ detail: [id: number] }>()

const canvas = ref<HTMLElement>()
const zoom = ref(1)
const scale = ref(1)

const NODE_W = computed(() => 220 * scale.value)
const NODE_H = computed(() => 164 * scale.value)
const GAP = computed(() => 28 * scale.value)
const PADDING = computed(() => 20 * scale.value)

function openDetail(device: DeviceOverview) {
  emit('detail', device.instance_id)
}

const layoutKey = computed(() =>
  JSON.stringify([
    props.devices.map((d) => d.instance_id),
    props.relations,
    NODE_W.value,
    NODE_H.value,
    GAP.value,
    PADDING.value,
  ]),
)

const positions = computed(() => {
  layoutKey.value
  return layoutDeviceTopology(props.devices, props.relations, {
    nodeWidth: NODE_W.value,
    nodeHeight: NODE_H.value,
    columnGap: GAP.value * 1.5,
    rowGap: GAP.value * 2.5,
    padding: PADDING.value,
  })
})

const graphSize = computed(() => {
  const nodeW = NODE_W.value
  const nodeH = NODE_H.value
  const pad = PADDING.value
  return {
    width:
      Math.max(1, ...props.devices.map((d) => (positions.value[d.instance_id]?.x ?? 0) + nodeW)) +
      pad,
    height:
      Math.max(1, ...props.devices.map((d) => (positions.value[d.instance_id]?.y ?? 0) + nodeH)) +
      pad,
  }
})

function edgePath(edge: DeviceRelation) {
  const a = positions.value[edge.source]
  const b = positions.value[edge.target]
  if (!a || !b) return ''
  const nodeW = NODE_W.value
  const nodeH = NODE_H.value
  const upward = a.y > b.y
  const portX = (id: number, other: number, upper: boolean) => {
    const origin = positions.value[id]
    const peers = [
      ...new Set(
        props.relations.flatMap((r) =>
          r.source === id ? [r.target] : r.target === id ? [r.source] : [],
        ),
      ),
    ]
      .filter((peer) => positions.value[peer] && positions.value[peer].y < origin.y === upper)
      .sort((x, y) => positions.value[x].x - positions.value[y].x || x - y)
    return origin.x + (nodeW * (peers.indexOf(other) + 1)) / (peers.length + 1)
  }
  const sx = portX(edge.source, edge.target, upward),
    sy = a.y + (upward ? 0 : nodeH)
  const tx = portX(edge.target, edge.source, !upward),
    ty = b.y + (upward ? nodeH : 0)
  if (a.y === b.y) {
    const side = Math.max(a.y, b.y) + nodeH + 14 * scale.value
    return `M ${sx} ${a.y + nodeH} V ${side} H ${tx} V ${b.y + nodeH}`
  }
  const mid = (sy + ty) / 2
  const radius = Math.min(10 * scale.value, Math.abs(tx - sx) / 2, Math.abs(ty - sy) / 4)
  if (radius < 1) return `M ${sx} ${sy} L ${tx} ${ty}`
  const dy = upward ? -1 : 1,
    dx = tx > sx ? 1 : -1
  return `M ${sx} ${sy} V ${mid - dy * radius} Q ${sx} ${mid} ${sx + dx * radius} ${mid} H ${tx - dx * radius} Q ${tx} ${mid} ${tx} ${mid + dy * radius} V ${ty}`
}

function zoomBy(factor: number) {
  zoom.value = Math.min(1.5, Math.max(0.6, zoom.value * factor))
}

const panning = ref(false)
let panOrigin: { x: number; y: number; left: number; top: number } | null = null

function startPan(event: PointerEvent) {
  const el = canvas.value
  const target = event.target as HTMLElement
  if (!el || event.button !== 0) return
  if (target.closest('.device-topology__node')) return
  panOrigin = { x: event.clientX, y: event.clientY, left: el.scrollLeft, top: el.scrollTop }
  panning.value = true
  el.setPointerCapture(event.pointerId)
}

function movePan(event: PointerEvent) {
  const el = canvas.value
  if (!el || !panOrigin) return
  el.scrollLeft = panOrigin.left - (event.clientX - panOrigin.x)
  el.scrollTop = panOrigin.top - (event.clientY - panOrigin.y)
}

function endPan(event: PointerEvent) {
  if (!panOrigin) return
  panOrigin = null
  panning.value = false
  if (canvas.value?.hasPointerCapture(event.pointerId)) {
    canvas.value.releasePointerCapture(event.pointerId)
  }
}

/** Wheel over blank canvas zooms; over a card it keeps native scrolling. */
function wheelZoom(event: WheelEvent) {
  if ((event.target as HTMLElement).closest('.device-topology__node')) return
  event.preventDefault()
  zoomBy(Math.exp(-event.deltaY * 0.002))
}

function zoomToFit() {
  const el = canvas.value
  if (!el) return
  const margin = 40 * scale.value
  const fit = Math.min(
    (el.clientWidth - margin) / graphSize.value.width,
    (el.clientHeight - margin) / graphSize.value.height,
  )
  zoom.value = Math.min(1.5, Math.max(0.6, fit))
}

function moveHighlight(event: PointerEvent) {
  const card = event.currentTarget as HTMLElement
  const bounds = card.getBoundingClientRect()
  card.style.setProperty('--highlight-x', `${(event.clientX - bounds.left) / zoom.value}px`)
  card.style.setProperty('--highlight-y', `${(event.clientY - bounds.top) / zoom.value}px`)
}

function clearHighlight(event: PointerEvent) {
  const card = event.currentTarget as HTMLElement
  card.style.removeProperty('--highlight-x')
  card.style.removeProperty('--highlight-y')
}

useResizeObserver(canvas, () => {
  scale.value = parseFloat(getComputedStyle(document.documentElement).fontSize) / 100
})

function scrollCanvasToBottom() {
  const el = canvas.value
  if (!el) return
  el.scrollTop = el.scrollHeight
  el.scrollLeft = Math.max(0, (el.scrollWidth - el.clientWidth) / 2)
}

watch(
  () => layoutKey.value,
  async () => {
    await nextTick()
    scrollCanvasToBottom()
  },
  { flush: 'post' },
)

onMounted(() => {
  void nextTick().then(scrollCanvasToBottom)
})
</script>

<style scoped lang="scss">
.device-topology {
  position: relative;
  display: flex;
  flex-direction: column;
  min-height: 0;
  height: 100%;

  .device-topology__canvas {
    flex: 1;
    min-height: 3.2rem;
    position: relative;
    overflow: auto;
    background-image:
      radial-gradient(
        ellipse at 20% 15%,
        color-mix(in srgb, var(--vt-color-chart-pv) 7%, transparent),
        transparent 60%
      ),
      radial-gradient(
        ellipse at 85% 85%,
        color-mix(in srgb, var(--vt-color-accent) 6%, transparent),
        transparent 55%
      ),
      radial-gradient(var(--vt-border-color) 1px, transparent 1px);
    background-size:
      100% 100%,
      100% 100%,
      18px 18px;
    cursor: grab;
    touch-action: none;

    &.is-panning {
      cursor: grabbing;
      user-select: none;
    }
  }

  .device-topology__zoom {
    position: absolute;
    top: 0.12rem;
    right: 0.12rem;
    z-index: 2;
    display: flex;
    gap: 0.08rem;

    .el-button + .el-button {
      margin: 0;
    }
  }

  .device-topology__legend {
    position: absolute;
    top: 0.12rem;
    left: 0.12rem;
    z-index: 2;
    display: flex;
    gap: 0.14rem;
    margin: 0;
    padding: 0.06rem 0.1rem;
    list-style: none;
    border: 0.01rem solid var(--vt-border-color-soft);
    border-radius: var(--vt-radius-sm);
    background: color-mix(in srgb, var(--vt-bg-page) 85%, transparent);
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-xs);

    li {
      display: inline-flex;
      align-items: center;
      gap: 0.05rem;
    }
  }

  .device-topology__legend i,
  .device-topology__status i {
    width: 0.07rem;
    height: 0.07rem;
    border-radius: 50%;
    background: currentColor;
  }

  .device-topology__legend .is-connected i {
    color: var(--vt-color-success);
  }
  .device-topology__legend .is-disconnected i {
    color: var(--vt-color-danger);
  }
  .device-topology__legend .is-partial i,
  .device-topology__status.is-partial i {
    color: var(--vt-color-warning);
    background: currentColor;
  }

  .device-topology__stage {
    position: relative;
    margin: 0.56rem auto 0.2rem;
  }

  .device-topology__edges {
    position: absolute;
    inset: 0;
    pointer-events: none;

    path {
      fill: none;
      stroke: var(--vt-text-secondary);
      stroke-width: 1.25;
    }
  }

  .device-topology__node {
    position: absolute;
    box-sizing: border-box;
    width: 2.2rem;
    min-height: 1.64rem;
    display: flex;
    flex-direction: column;
    padding: 0.1rem 0.12rem;
    background: linear-gradient(
      145deg,
      color-mix(in srgb, var(--vt-color-chart-pv) 24%, var(--vt-bg-page)),
      color-mix(in srgb, var(--vt-color-chart-ess) 16%, var(--vt-bg-page))
    );
    box-shadow: 0 0.03rem 0.12rem color-mix(in srgb, var(--vt-bg-body) 20%, transparent);
    border: 0.01rem solid var(--vt-border-color-strong);
    border-radius: var(--vt-radius-sm);
    color: var(--vt-text-primary);
    font-family: var(--vt-font-family-base);
    transition:
      border-color 180ms ease,
      box-shadow 180ms ease;

    &::before {
      content: '';
      position: absolute;
      inset: 0;
      border-radius: inherit;
      pointer-events: none;
      opacity: 0;
      background: radial-gradient(
        1.8rem circle at var(--highlight-x, 50%) var(--highlight-y, 50%),
        color-mix(in srgb, var(--vt-color-chart-pv) 16%, transparent),
        transparent 75%
      );
      transition: opacity 180ms ease;
    }

    &.is-clickable:hover,
    &.is-clickable:focus-visible {
      border-color: color-mix(in srgb, var(--vt-color-chart-pv) 65%, var(--vt-border-color));
      box-shadow: 0 0.05rem 0.18rem color-mix(in srgb, var(--vt-bg-body) 32%, transparent);
      &::before {
        opacity: 1;
      }

      .device-topology__title strong,
      .device-topology__metrics strong {
        color: var(--vt-color-chart-pv);
      }

      .device-topology__title span,
      .device-topology__updated {
        color: var(--vt-text-primary);
      }
    }

    @media (prefers-reduced-motion: reduce) {
      &,
      &::before,
      .device-topology__title strong,
      .device-topology__title span,
      .device-topology__metrics strong,
      .device-topology__updated {
        transition: none;
      }
    }

    &::after {
      content: '';
      position: absolute;
      top: -0.01rem;
      left: -0.01rem;
      right: -0.01rem;
      height: 0.03rem;
      border-radius: var(--vt-radius-sm) var(--vt-radius-sm) 0 0;
      background: var(--vt-text-secondary);
      opacity: 0.6;
    }

    &.is-partial::after {
      background: var(--vt-color-warning);
      opacity: 1;
    }

    &.is-connected::after {
      background: var(--vt-color-success);
      opacity: 1;
    }

    &.is-disconnected {
      border-color: color-mix(in srgb, var(--vt-color-danger) 55%, var(--vt-border-color-strong));
      background: linear-gradient(
        145deg,
        color-mix(in srgb, var(--vt-color-danger) 14%, var(--vt-bg-page)),
        color-mix(in srgb, var(--vt-color-chart-ess) 10%, var(--vt-bg-page))
      );

      &::after {
        background: var(--vt-color-danger);
        opacity: 1;
      }
    }

    &.is-muted {
      opacity: 0.35;
    }

    &.is-clickable {
      cursor: pointer;
    }

    &:focus-visible {
      outline: 2px solid var(--vt-color-accent);
      outline-offset: 3px;
    }
  }

  .device-topology__head {
    display: flex;
    align-items: center;
    gap: 0.1rem;

    :deep(.device-glyph) {
      box-sizing: border-box;
      width: 0.5rem;
      height: 0.5rem;
      padding: 0.03rem;
    }
  }

  .device-topology__title {
    min-width: 0;
    flex: 1;

    strong,
    span {
      transition: color 180ms ease;
    }

    strong {
      display: block;
      font-size: 0.15rem;
      font-weight: 600;
      line-height: 1.25;
      overflow-wrap: anywhere;
    }

    span {
      display: block;
      margin-top: 0.03rem;
      color: var(--vt-text-secondary);
      font-size: 0.12rem;
      line-height: 1.2;
    }
  }

  .device-topology__metrics {
    margin: 0.06rem 0 0;
    padding: 0;
    list-style: none;

    li {
      display: flex;
      justify-content: space-between;
      gap: 0.06rem;
      font-size: 0.12rem;
      line-height: 1.35;

      span {
        color: var(--vt-text-secondary);
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
      }

      strong {
        flex-shrink: 0;
        font-size: 0.16rem;
        font-weight: 600;
        line-height: 1.25;
        font-variant-numeric: tabular-nums;
        transition: color 180ms ease;
      }

      small {
        margin-left: 0.03rem;
        color: var(--vt-text-secondary);
        font-size: 0.11rem;
        font-weight: 400;
      }
    }
  }

  .device-topology__metrics-empty {
    color: var(--vt-text-secondary);
  }

  .device-topology__status {
    flex-shrink: 0;
    display: inline-flex;
    align-items: center;
    gap: 0.05rem;
    margin-left: auto;
    font-size: 0.12rem;
    color: var(--vt-text-secondary);
    &.is-connected {
      color: var(--vt-color-success);
    }
    &.is-disconnected {
      color: var(--vt-color-danger);
      font-weight: 600;
    }
  }
  .device-topology__footer {
    display: flex;
    align-items: center;
    gap: 0.08rem;
    margin-top: auto;
    padding-top: 0.06rem;
    border-top: 0.01rem dashed var(--vt-border-color-soft);
  }

  .device-topology__updated {
    display: inline-flex;
    align-items: center;
    gap: 0.05rem;
    min-width: 0;
    color: var(--vt-text-secondary);
    font-size: 0.12rem;
    line-height: 1.2;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    transition: color 180ms ease;

    &.is-stale {
      color: var(--vt-color-warning);
    }

    em {
      padding: 0 0.04rem;
      border-radius: var(--vt-radius-sm);
      background: color-mix(in srgb, var(--vt-color-warning) 16%, transparent);
      font-style: normal;
      font-size: 0.11rem;
    }
  }
}
</style>
