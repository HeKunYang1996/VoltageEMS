<template>
  <dl class="indicator-tiles">
    <div
      v-for="item in items"
      :key="item.label"
      :title="item.hint"
      class="indicator-tiles__tile"
      :class="!loading && item.tone ? `is-${item.tone}` : ''"
    >
      <dt>{{ item.label }}</dt>
      <dd>
        <span class="indicator-tiles__value"
          >{{ loading ? '—' : item.value }}<small v-if="item.unit">{{ item.unit }}</small></span
        >
        <span
          v-if="!loading && item.progress != null"
          class="indicator-tiles__progress"
          aria-hidden="true"
          ><i :style="{ width: Math.min(100, Math.max(0, item.progress)) + '%' }"></i
        ></span>
        <span v-if="!loading && item.note" class="indicator-tiles__note">{{ item.note }}</span>
      </dd>
    </div>
  </dl>
</template>
<script setup lang="ts">
export interface IndicatorItem {
  label: string
  value: string
  unit?: string
  note?: string
  hint?: string
  /** 0–100; renders a thin bar under the value. */
  progress?: number | null
  tone?: 'warning' | 'good'
}
defineProps<{ items: IndicatorItem[]; loading?: boolean }>()
</script>
<style scoped lang="scss">
.indicator-tiles {
  flex: 1;
  min-height: 0;
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  grid-auto-rows: minmax(0, 1fr);
  gap: 8px;
  margin: 0;
}
.indicator-tiles__tile {
  --tile-accent: var(--vt-color-chart-pv);
  position: relative;
  min-width: 0;
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: 4px;
  // Figma: VT/Statistics/Indicator tile — padding 0 14px, gap 4px, radius 4px,
  // fill rgba(255,255,255,.08), stroke rgba(255,255,255,.1).
  padding: 0 14px;
  overflow: hidden;
  border: 1px solid var(--vt-border-color-soft);
  border-radius: 4px;
  background: var(--vt-bg-muted);
  &.is-warning {
    --tile-accent: var(--vt-color-warning);
    .indicator-tiles__value {
      color: var(--vt-color-warning);
    }
  }
  &.is-good {
    --tile-accent: var(--vt-color-chart-online);
  }
  dt {
    flex-shrink: 0;
    overflow: hidden;
    color: var(--vt-text-secondary);
    font-size: 12px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  dd {
    min-width: 0;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
}
.indicator-tiles__value {
  color: var(--vt-text-primary);
  // Figma: VT/Large / 18 — 18px / 400 / 25.2px.
  font-size: 18px;
  font-weight: 400;
  font-variant-numeric: tabular-nums;
  line-height: 1.4;
  white-space: nowrap;
  small {
    margin-left: 4px;
    color: var(--vt-text-secondary);
    font-size: 12px;
    font-weight: 400;
  }
}
.indicator-tiles__progress {
  height: 4px;
  overflow: hidden;
  border-radius: 2px;
  background: var(--vt-bg-hover);
  i {
    display: block;
    height: 100%;
    border-radius: 2px;
    background: var(--tile-accent);
  }
}
.indicator-tiles__note {
  overflow: hidden;
  color: var(--vt-text-secondary);
  font-size: 11px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
