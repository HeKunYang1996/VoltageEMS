<template>
  <div class="report-period">
    <div class="report-period__controls">
      <div class="report-period__modes" role="group" aria-label="Report period">
        <button
          v-for="item in modes"
          :key="item.value"
          type="button"
          :class="{ 'is-active': period === item.value }"
          :aria-pressed="period === item.value"
          @click="$emit('update:period', item.value)"
        >
          {{ item.label }}
        </button>
      </div>
      <el-date-picker
        v-if="period === 'day'"
        :model-value="day"
        type="date"
        value-format="YYYY-MM-DD"
        format="MMM DD, YYYY"
        :clearable="false"
        aria-label="Report day"
        @update:model-value="$emit('update:day', $event)"
      />
      <el-date-picker
        v-else-if="period === 'month'"
        :model-value="month"
        type="month"
        value-format="YYYY-MM"
        format="MMM YYYY"
        :clearable="false"
        aria-label="Report month"
        @update:model-value="$emit('update:month', $event)"
      />
      <el-date-picker
        v-else
        :model-value="custom"
        type="daterange"
        value-format="YYYY-MM-DD"
        format="YYYY-MM-DD"
        range-separator="To"
        start-placeholder="Start date"
        end-placeholder="End date"
        aria-label="Custom report dates"
        @update:model-value="$emit('update:custom', $event)"
      />
    </div>
    <div class="report-period__right">
      <slot />
    </div>
  </div>
</template>
<script setup lang="ts">
import type { ReportPeriod } from '@/utils/productionStatistics'
defineProps<{
  period: ReportPeriod
  day: string
  month: string
  custom: string[] | null
}>()
defineEmits<{
  'update:period': [value: ReportPeriod]
  'update:day': [value: string]
  'update:month': [value: string]
  'update:custom': [value: string[] | null]
}>()
const modes = [
  { label: 'Day', value: 'day' as const },
  { label: 'Month', value: 'month' as const },
  { label: 'Custom', value: 'custom' as const },
]
</script>
<style scoped lang="scss">
.report-period {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 12px;
  &__controls,
  &__right {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px;
  }
  &__modes {
    // Figma: three standalone tab buttons, each 32px tall with 0 16px padding.
    // There is no wrapping border or inner padding in the design.
    display: flex;
    align-items: center;
    button {
      font: inherit;
      display: inline-flex;
      align-items: center;
      height: 32px;
      padding: 0 16px;
      border: 0;
      font-size: 13px;
      line-height: 1.4;
      cursor: pointer;
      color: var(--vt-text-secondary);
      background: transparent;
      transition:
        color var(--vt-transition-fast),
        background-color var(--vt-transition-fast);
      &:hover {
        color: var(--vt-text-primary);
        background: var(--vt-bg-muted);
      }
      &.is-active {
        background: var(--vt-color-primary);
        color: var(--vt-text-on-brand);
      }
      &:focus-visible {
        outline: 2px solid var(--vt-color-accent);
        outline-offset: -2px;
      }
    }
  }
  &__controls :deep(.el-date-editor) {
    width: 210px;
    min-width: 170px;
  }
  &__controls :deep(.el-date-editor--daterange) {
    width: 350px;
    min-width: 270px;
  }
}
</style>
