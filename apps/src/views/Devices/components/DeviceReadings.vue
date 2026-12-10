<template>
  <div class="device-readings">
    <div v-for="metric in metrics" :key="metric.id" class="device-readings__item">
      <span class="device-readings__label">{{ metric.name }}</span>
      <div class="device-readings__value" :class="{ 'is-missing': !metric.available }">
        <strong>{{ metric.value }}</strong
        ><small v-if="metric.unit">{{ metric.unit }}</small>
      </div>
      <span v-if="metric.quality !== 'fresh'" class="device-readings__quality">{{
        qualityLabel(metric.quality)
      }}</span>
    </div>
  </div>
</template>
<script setup lang="ts">
import type { DeviceMetric } from '@/types/deviceCenter'
import { qualityLabel } from '@/utils/deviceCenter'
defineProps<{ metrics: DeviceMetric[] }>()
</script>
<style scoped lang="scss">
.device-readings {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(100%, 1.65rem), 2.2rem));
  gap: 0.2rem 0.28rem;
  &__item {
    min-width: 0;
  }
  &__label {
    display: block;
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-sm);
    overflow-wrap: anywhere;
  }
  &__value {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 0.06rem;
    margin-top: 0.08rem;
    strong {
      font-size: var(--vt-font-size-md);
      font-weight: 600;
      font-variant-numeric: tabular-nums;
      overflow-wrap: anywhere;
    }
    small {
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-xs);
    }
    &.is-missing {
      color: var(--vt-text-secondary);
    }
  }
  &__quality {
    display: block;
    margin-top: 0.04rem;
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-xs);
  }
}
@media (max-width: 900px) {
  .device-readings {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}
</style>
