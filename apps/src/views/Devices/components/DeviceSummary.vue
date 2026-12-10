<template>
  <aside class="device-summary" aria-label="Selected device summary">
    <header>
      <h2>Device summary</h2>
      <el-button text :icon="Close" aria-label="Close device summary" @click="emit('close')" />
    </header>
    <div class="device-summary__identity">
      <DeviceGlyph :kind="device.kind" />
      <div>
        <h3>{{ device.instance_name }}</h3>
        <span>{{ device.typeLabel }} · #{{ device.instance_id }}</span>
      </div>
    </div>
    <div class="device-summary__status">
      <el-tag :type="device.connectionState.tone" effect="plain">{{
        device.connectionState.text
      }}</el-tag>
    </div>
    <p class="device-summary__updated">Last updated: {{ sampleTime }}</p>
    <p v-if="device.quality === 'stale'" class="device-summary__notice">
      Readings may be outdated. Verify on the device detail page when available.
    </p>
    <div class="device-summary__metrics">
      <div
        v-for="metric in device.metrics"
        :key="metric.id"
        :class="{ 'is-stale': metric.quality !== 'fresh' }"
      >
        <span>{{ metric.name }}</span
        ><strong
          >{{ metric.value }} <small>{{ metric.unit }}</small></strong
        >
      </div>
      <p v-if="!device.metrics.length">No overview points are defined for this device.</p>
    </div>
    <section v-if="device.attachments.length" class="device-summary__section">
      <h3>Attached PV</h3>
      <div
        v-for="pv in device.attachments"
        :key="pv.instance_id"
        class="device-summary__attachment"
      >
        <DeviceGlyph kind="pv" />
        <div>
          <strong>{{ pv.instance_name }}</strong
          ><span v-for="metric in pv.metrics.slice(0, 2)" :key="metric.id"
            >{{ metric.name }}: {{ metric.value }} {{ metric.unit
            }}<small v-if="metric.quality !== 'fresh'">
              · {{ QUALITY_LABELS[metric.quality] }}</small
            ></span
          >
        </div>
      </div>
    </section>
    <section v-if="related.length" class="device-summary__section">
      <h3>Related devices ({{ related.length }})</h3>
      <button
        v-for="item in related"
        :key="item.instance_id"
        type="button"
        class="device-summary__relation"
        @click="emit('select', item.instance_id)"
      >
        <DeviceGlyph :kind="item.kind" /><span>{{ item.instance_name }}</span
        ><el-icon><ArrowRight /></el-icon>
      </button>
    </section>
  </aside>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { Close, ArrowRight } from '@element-plus/icons-vue'
import type { DeviceOverview } from '@/types/deviceCenter'
import { QUALITY_LABELS } from '@/utils/deviceCenter'
import DeviceGlyph from './DeviceGlyph.vue'
const props = defineProps<{ device: DeviceOverview; devices: DeviceOverview[] }>()
const emit = defineEmits<{ close: []; select: [id: number] }>()
const related = computed(() =>
  props.devices.filter((d) => props.device.relatedIds.includes(d.instance_id)),
)
const sampleTime = computed(() =>
  props.device.updatedAt ? new Date(props.device.updatedAt).toLocaleString() : 'Unavailable',
)
</script>

<style scoped lang="scss">
.device-summary {
  background: var(--vt-bg-glass);
  border: 0.01rem solid var(--vt-border-color);
  padding: 0.2rem;
  overflow-y: auto;
  height: 100%;
  min-height: 0;
  min-width: 0;
  h2,
  h3,
  p {
    margin: 0;
  }
  h2 {
    font-size: var(--vt-font-size-md);
  }
  h3 {
    font-size: var(--vt-font-size-base);
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 0.18rem;
  }
  &__identity {
    display: flex;
    gap: 0.12rem;
    align-items: center;
    h3 {
      overflow-wrap: anywhere;
    }
    span {
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-xs);
    }
  }
  &__status {
    display: flex;
    flex-wrap: wrap;
    gap: 0.08rem;
    margin: 0.18rem 0 0.1rem;
  }
  &__updated {
    font-size: var(--vt-font-size-xs);
    color: var(--vt-text-secondary);
  }
  &__notice {
    margin-top: 0.12rem !important;
    padding: 0.1rem;
    background: var(--vt-bg-muted);
    color: var(--vt-color-warning);
    font-size: var(--vt-font-size-xs);
  }
  &__metrics {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 0.12rem;
    margin: 0.2rem 0;
    > div {
      padding: 0.12rem;
      background: var(--vt-bg-muted);
      min-width: 0;
    }
    span {
      display: block;
      font-size: var(--vt-font-size-xs);
      color: var(--vt-text-secondary);
    }
    strong {
      display: block;
      font-size: var(--vt-font-size-lg);
      font-variant-numeric: tabular-nums;
      margin-top: 0.08rem;
      overflow-wrap: anywhere;
    }
    small {
      font-size: var(--vt-font-size-xs);
      font-weight: 400;
    }
    > p {
      grid-column: 1/-1;
      font-size: var(--vt-font-size-sm);
      color: var(--vt-text-secondary);
    }
    .is-stale strong {
      color: var(--vt-text-secondary);
    }
  }
  &__section {
    border-top: 0.01rem solid var(--vt-border-color-soft);
    padding-top: 0.16rem;
    margin-top: 0.16rem;
  }
  &__attachment,
  &__relation {
    display: flex;
    align-items: center;
    gap: 0.1rem;
    padding: 0.12rem 0;
    width: 100%;
    text-align: left;
    color: var(--vt-text-primary);
    font: inherit;
  }
  &__attachment span {
    display: block;
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-xs);
  }
  &__relation {
    background: transparent;
    border: 0;
    border-bottom: 0.01rem solid var(--vt-border-color-soft);
    cursor: pointer;
    > span:not(.device-glyph) {
      flex: 1;
      overflow-wrap: anywhere;
    }
  }
}
</style>
