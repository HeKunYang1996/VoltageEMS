<template>
  <section class="device-topology">
    <header class="device-topology__toolbar">
      <div>
        <strong>Device relationships</strong>
      </div>
      <div class="device-topology__controls">
        <el-radio-group v-model="density" size="small" aria-label="Topology information density"
          ><el-radio-button value="simple">Simple</el-radio-button
          ><el-radio-button value="detail">Detailed</el-radio-button></el-radio-group
        >
        <el-button :icon="ZoomOut" circle aria-label="Zoom out" @click="zoomBy(0.8)" />
        <el-button :icon="ZoomIn" circle aria-label="Zoom in" @click="zoomBy(1.25)" />
        <el-button :icon="FullScreen" aria-label="Fit topology to view" @click="fitView"
          >Fit view</el-button
        >
      </div>
    </header>
    <div
      ref="canvas"
      class="device-topology__canvas"
      @pointerdown="startPan"
      @pointermove="movePan"
      @pointerup="stopPan"
      @pointercancel="stopPan"
    >
      <div
        v-if="devices.length"
        class="device-topology__stage"
        :style="{
          width: `${graphSize.width}px`,
          height: `${graphSize.height}px`,
          transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoom})`,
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
            :class="{ 'is-selected': [edge.source, edge.target].includes(selectedId ?? -1) }"
          />
        </svg>
        <button
          v-for="device in devices"
          :key="device.instance_id"
          :ref="(el) => setElement(device.instance_id, el as HTMLElement | null)"
          type="button"
          class="device-topology__node"
          :class="{
            'is-selected': selectedId === device.instance_id,
            'is-muted': !matchingIds.includes(device.instance_id),
          }"
          :style="{
            left: `${positions[device.instance_id]?.x ?? 0}px`,
            top: `${positions[device.instance_id]?.y ?? 0}px`,
          }"
          :aria-label="`Select ${device.instance_name}`"
          :aria-pressed="selectedId === device.instance_id"
          @click="emit('select', device.instance_id)"
        >
          <div class="device-topology__identity">
            <DeviceGlyph :kind="device.kind" />
            <div>
              <strong>{{ device.instance_name }}</strong
              ><span>{{ device.typeLabel }}</span>
            </div>
          </div>
          <div v-if="density === 'detail'" class="device-topology__metrics">
            <div v-for="metric in device.metrics.slice(0, 2)" :key="metric.id">
              <span>{{ metric.name }}</span
              ><strong
                >{{ metric.value }} <small>{{ metric.unit }}</small></strong
              >
            </div>
            <span v-if="!device.metrics.length">No overview data</span>
          </div>
          <div
            class="device-topology__quality"
            :class="`device-topology__quality--${device.connectionState.status}`"
          >
            <span />{{ device.connectionState.text }}
          </div>
          <div v-if="device.attachments.length" class="device-topology__attachments">
            <div v-for="pv in device.attachments" :key="pv.instance_id">
              <el-icon><Sunny /></el-icon><span>{{ pv.instance_name }}</span
              ><span
                v-if="density === 'detail' && pv.metrics[0]"
                :class="{ 'is-unverified': pv.metrics[0].quality !== 'fresh' }"
                >{{ pv.metrics[0].value }} {{ pv.metrics[0].unit
                }}<small v-if="pv.metrics[0].quality !== 'fresh'">
                  · {{ qualityLabel(pv.metrics[0].quality) }}</small
                ></span
              >
            </div>
          </div>
        </button>
      </div>
      <el-empty v-else description="No devices in the saved topology" />
    </div>
  </section>
</template>

<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { useResizeObserver } from '@vueuse/core'
import { FullScreen, ZoomIn, ZoomOut, Sunny } from '@element-plus/icons-vue'
import type { DeviceOverview, DeviceRelation } from '@/types/deviceCenter'
import { qualityLabel } from '@/utils/deviceCenter'
import DeviceGlyph from './DeviceGlyph.vue'

const props = defineProps<{
  devices: DeviceOverview[]
  relations: DeviceRelation[]
  selectedId: number | null
  matchingIds: number[]
}>()
const emit = defineEmits<{ select: [id: number] }>()
const canvas = ref<HTMLElement>()
const density = ref('detail')
const scale = ref(1)
const zoom = ref(1)
const pan = reactive({ x: 0, y: 0 })
const viewport = reactive({ width: 0, height: 0 })
const measured = ref<Record<number, { width: number; height: number }>>({})
const elements = new Map<number, HTMLElement>()
let observer: ResizeObserver | undefined
let drag: { id: number; x: number; y: number; panX: number; panY: number } | null = null

function measure() {
  const sizes = Object.fromEntries(
    [...elements].map(([id, element]) => [
      id,
      { width: element.offsetWidth, height: element.offsetHeight },
    ]),
  )
  if (JSON.stringify(sizes) !== JSON.stringify(measured.value)) measured.value = sizes
}
function setElement(id: number, element: HTMLElement | null) {
  const previous = elements.get(id)
  if (previous === element) return
  if (previous) observer?.unobserve(previous)
  if (element) {
    elements.set(id, element)
    observer?.observe(element)
  } else elements.delete(id)
}
onMounted(() => {
  observer = new ResizeObserver(measure)
  elements.forEach((element) => observer!.observe(element))
  measure()
})
onBeforeUnmount(() => observer?.disconnect())
const layout = computed(() =>
  JSON.stringify([
    props.devices.map((d) => [d.instance_id, d.kind, d.attachments.length]),
    props.relations,
  ]),
)
const size = (id: number, count: number) =>
  measured.value[id] ?? {
    width: 260 * scale.value,
    height: ((density.value === 'detail' ? 200 : 125) + count * 55) * scale.value,
  }
const positions = computed(() => {
  const [items, edges] = JSON.parse(layout.value) as [
    Array<[number, string, number]>,
    DeviceRelation[],
  ]
  const result: Record<number, { x: number; y: number }> = {}
  if (!items.length) return result
  const gap = 45 * scale.value
  const padding = 24 * scale.value
  if (!edges.length) {
    let y = padding
    for (let offset = 0; offset < items.length; offset += 3) {
      const row = items.slice(offset, offset + 3)
      let x = padding
      row.forEach(([id, , count]) => {
        result[id] = { x, y }
        x += size(id, count).width + gap
      })
      y += Math.max(...row.map(([id, , count]) => size(id, count).height)) + gap
    }
    return result
  }
  const levels = new Map<number, number>()
  const queue = items.filter(([, kind]) => ['hybrid', 'inverter'].includes(kind)).map(([id]) => id)
  if (!queue.length) queue.push(items[0][0])
  queue.forEach((id) => levels.set(id, 0))
  for (let i = 0; i < queue.length; i++) {
    const current = queue[i]
    for (const edge of edges) {
      const next =
        edge.source === current ? edge.target : edge.target === current ? edge.source : undefined
      if (next !== undefined && !levels.has(next)) {
        levels.set(next, levels.get(current)! + 1)
        queue.push(next)
      }
    }
  }
  const columns = new Map<number, typeof items>()
  items.forEach((item) => {
    const level = levels.get(item[0]) ?? 0
    columns.set(level, [...(columns.get(level) ?? []), item])
  })
  let x = padding
  for (const [, column] of [...columns].sort(([a], [b]) => a - b)) {
    let y = padding
    column.forEach(([id, , count]) => {
      result[id] = { x, y }
      y += size(id, count).height + gap
    })
    x += Math.max(...column.map(([id, , count]) => size(id, count).width)) + gap * 2
  }
  return result
})
const graphSize = computed(() => ({
  width:
    Math.max(
      1,
      ...props.devices.map(
        (d) =>
          (positions.value[d.instance_id]?.x ?? 0) +
          size(d.instance_id, d.attachments.length).width,
      ),
    ) +
    24 * scale.value,
  height:
    Math.max(
      1,
      ...props.devices.map(
        (d) =>
          (positions.value[d.instance_id]?.y ?? 0) +
          size(d.instance_id, d.attachments.length).height,
      ),
    ) +
    24 * scale.value,
}))
function edgePath(edge: DeviceRelation) {
  const a = positions.value[edge.source],
    b = positions.value[edge.target]
  if (!a || !b) return ''
  const first = props.devices.find((d) => d.instance_id === edge.source)!,
    second = props.devices.find((d) => d.instance_id === edge.target)!
  const as = size(first.instance_id, first.attachments.length),
    bs = size(second.instance_id, second.attachments.length)
  const right = a.x <= b.x
  const sx = a.x + (right ? as.width : 0),
    sy = a.y + as.height / 2
  const tx = b.x + (right ? 0 : bs.width),
    ty = b.y + bs.height / 2
  const mid =
    a.x === b.x ? Math.max(a.x + as.width, b.x + bs.width) + 20 * scale.value : (sx + tx) / 2
  return `M ${sx} ${sy} H ${mid} V ${ty} H ${tx}`
}
function fitView() {
  if (!viewport.width || !viewport.height) return
  zoom.value = Math.min(
    1,
    Math.max(
      0.1,
      Math.min(viewport.width / graphSize.value.width, viewport.height / graphSize.value.height) *
        0.9,
    ),
  )
  pan.x = (viewport.width - graphSize.value.width * zoom.value) / 2
  pan.y = (viewport.height - graphSize.value.height * zoom.value) / 2
}
function zoomBy(factor: number) {
  const before = zoom.value,
    after = Math.min(1.8, Math.max(0.1, before * factor))
  pan.x = viewport.width / 2 - ((viewport.width / 2 - pan.x) * after) / before
  pan.y = viewport.height / 2 - ((viewport.height / 2 - pan.y) * after) / before
  zoom.value = after
}
function startPan(event: PointerEvent) {
  if ((event.target as HTMLElement).closest('button') || event.button !== 0) return
  drag = { id: event.pointerId, x: event.clientX, y: event.clientY, panX: pan.x, panY: pan.y }
  canvas.value?.setPointerCapture(event.pointerId)
}
function movePan(event: PointerEvent) {
  if (!drag || drag.id !== event.pointerId) return
  pan.x = drag.panX + event.clientX - drag.x
  pan.y = drag.panY + event.clientY - drag.y
}
function stopPan() {
  drag = null
}
useResizeObserver(canvas, ([entry]) => {
  viewport.width = entry.contentRect.width
  viewport.height = entry.contentRect.height
  scale.value = parseFloat(getComputedStyle(document.documentElement).fontSize) / 100
  fitView()
})
watch(
  () => `${layout.value}:${density.value}:${graphSize.value.width}:${graphSize.value.height}`,
  async () => {
    await nextTick()
    fitView()
  },
)
</script>

<style scoped lang="scss">
.device-topology {
  display: flex;
  flex-direction: column;
  min-height: 0;
  height: 100%;
  &__toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.12rem;
    padding: 0.16rem 0.2rem;
    border-bottom: 0.01rem solid var(--vt-border-color-soft);
    strong {
      display: block;
      font-size: var(--vt-font-size-base);
    }
    span {
      font-size: var(--vt-font-size-xs);
      color: var(--vt-text-secondary);
    }
  }
  &__controls {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.08rem;
    .el-button + .el-button {
      margin: 0;
    }
  }
  &__canvas {
    flex: 1;
    min-height: 3.8rem;
    position: relative;
    overflow: hidden;
    touch-action: none;
    background-image: radial-gradient(var(--vt-border-color) 1px, transparent 1px);
    background-size: 20px 20px;
  }
  &__stage {
    position: absolute;
    inset: 0 auto auto 0;
    transform-origin: 0 0;
  }
  &__edges {
    position: absolute;
    inset: 0;
    pointer-events: none;
    path {
      fill: none;
      stroke: var(--vt-text-secondary);
      stroke-width: 1.5;
      &.is-selected {
        stroke: var(--vt-color-primary);
      }
    }
  }
  &__node {
    position: absolute;
    width: 2.6rem;
    padding: 0.16rem;
    background: var(--vt-bg-page);
    border: 0.01rem solid var(--vt-border-color-strong);
    border-radius: var(--vt-radius-md);
    color: var(--vt-text-primary);
    text-align: left;
    font-family: var(--vt-font-family-base);
    cursor: pointer;
    &.is-selected {
      border-color: var(--vt-color-primary);
    }
    &.is-muted {
      opacity: 0.35;
    }
  }
  &__identity {
    display: flex;
    align-items: center;
    gap: 0.1rem;
    > div {
      min-width: 0;
    }
    strong {
      display: block;
      overflow-wrap: anywhere;
      font-size: var(--vt-font-size-base);
    }
    span {
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-xs);
    }
  }
  &__metrics {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 0.12rem;
    margin-top: 0.16rem;
    span {
      display: block;
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-xs);
    }
    strong {
      display: block;
      margin-top: 0.06rem;
      font-size: var(--vt-font-size-lg);
      font-variant-numeric: tabular-nums;
      overflow-wrap: anywhere;
    }
    small {
      font-size: var(--vt-font-size-xs);
      font-weight: 400;
    }
  }
  &__quality {
    display: flex;
    align-items: center;
    gap: 0.05rem;
    font-size: var(--vt-font-size-xs);
    color: var(--vt-text-secondary);
    margin-top: 0.12rem;
    > span {
      width: 0.05rem;
      height: 0.05rem;
      border-radius: 50%;
      background: currentColor;
    }
    &--online {
      color: var(--vt-color-success);
    }
    &--offline {
      color: var(--vt-text-secondary);
    }
    &--disconnected {
      color: var(--vt-color-warning);
    }
  }
  &__attachments {
    margin-top: 0.12rem;
    border-top: 0.01rem solid var(--vt-border-color-soft);
    padding-top: 0.1rem;
    font-size: var(--vt-font-size-xs);
    > div {
      display: flex;
      flex-wrap: wrap;
      gap: 0.05rem;
      align-items: center;
      padding: 0.04rem 0;
    }
    .el-icon {
      color: var(--vt-color-chart-pv);
    }
    .is-unverified {
      color: var(--vt-text-secondary);
    }
    small {
      font-size: inherit;
    }
  }
  footer {
    display: flex;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 0.08rem;
    padding: 0.12rem 0.2rem;
    border-top: 0.01rem solid var(--vt-border-color-soft);
    font-size: var(--vt-font-size-xs);
    color: var(--vt-text-secondary);
  }
}
</style>
