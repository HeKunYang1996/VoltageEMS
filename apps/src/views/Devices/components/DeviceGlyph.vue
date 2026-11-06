<template>
  <span class="device-glyph" aria-hidden="true">
    <img v-if="image" :src="image" alt="" />
    <el-icon v-else><component :is="icon" /></el-icon>
  </span>
</template>

<script setup lang="ts">
import { computed, type Component } from 'vue'
import { Cpu, Connection, Odometer, OfficeBuilding, Box } from '@element-plus/icons-vue'
import battery from '@/assets/icons/device-battery.svg'
import diesel from '@/assets/icons/device-diesel.svg'
import pv from '@/assets/icons/device-pv.svg'
import type { DeviceKind } from '@/types/deviceCenter'

const props = defineProps<{ kind: DeviceKind | 'pv' }>()
const image = computed(() => ({ battery, diesel, pv })[props.kind as 'battery' | 'diesel' | 'pv'])
const icons: Partial<Record<DeviceKind, Component>> = {
  hybrid: Cpu,
  inverter: Cpu,
  pcs: Connection,
  meter: Odometer,
  load: OfficeBuilding,
  other: Box,
}
const icon = computed(() => icons[props.kind as DeviceKind] ?? Box)
</script>

<style scoped lang="scss">
.device-glyph {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  width: 0.38rem;
  height: 0.38rem;
  padding: 0.07rem;
  background: var(--vt-bg-muted);
  border-radius: var(--vt-radius-md);
  color: var(--vt-text-regular);
  img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .el-icon {
    font-size: 0.24rem;
  }
}
</style>
