<template>
  <div class="device-alarm-view-switch" role="tablist" aria-label="Alarm records">
    <button
      v-for="option in VIEWS"
      :key="option.value"
      type="button"
      role="tab"
      :class="{ 'is-active': model === option.value }"
      :aria-selected="model === option.value"
      @click="model = option.value"
    >
      {{ option.label }}
    </button>
  </div>
</template>
<script setup lang="ts">
export type DeviceAlarmView = 'current' | 'history'
const VIEWS: Array<{ value: DeviceAlarmView; label: string }> = [
  { value: 'current', label: 'Current Records' },
  { value: 'history', label: 'History Records' },
]
const model = defineModel<DeviceAlarmView>({ required: true })
</script>
<style scoped lang="scss">
.device-alarm-view-switch {
  display: flex;
  flex: none;
  border: 0.01rem solid rgba(255, 255, 255, 0.2);
  border-radius: var(--vt-radius-sm);
  overflow: hidden;
  button {
    min-height: 0.32rem;
    padding: 0 0.16rem;
    font-size: var(--vt-font-size-sm);
    color: var(--vt-text-secondary);
    background: transparent;
    border: 0;
    white-space: nowrap;
    cursor: pointer;
    & + button {
      border-left: 0.01rem solid rgba(255, 255, 255, 0.2);
    }
    &.is-active {
      color: var(--vt-text-primary);
      background: rgba(255, 255, 255, 0.2);
    }
    &:focus-visible {
      outline: 0.02rem solid var(--vt-color-primary);
      outline-offset: -0.02rem;
    }
  }
}
</style>
