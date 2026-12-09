<template>
  <span
    class="device-glyph"
    :class="{ 'device-glyph--preview': size === 'preview' }"
    aria-hidden="true"
  >
    <img v-if="imageUrl" :src="imageUrl" alt="" />
    <el-icon v-else><component :is="icon" /></el-icon>
  </span>
</template>

<script setup lang="ts">
import { computed, type Component } from 'vue'
import { Cpu, Connection, Odometer, OfficeBuilding, Box } from '@element-plus/icons-vue'
import type { DeviceKind } from '@/types/deviceCenter'
import { deviceImageFileForProduct } from '@/utils/deviceCenter'
import { getProductInstanceImageUrl } from '@/utils/productInstanceImages'

const props = withDefaults(
  defineProps<{
    kind: DeviceKind | 'pv'
    productName?: string
    size?: 'inline' | 'preview'
  }>(),
  { size: 'inline' },
)

const imageUrl = computed(() => {
  const fromProduct = props.productName
    ? getProductInstanceImageUrl(deviceImageFileForProduct(props.productName))
    : undefined
  if (fromProduct) return fromProduct
  if (props.kind === 'pv') {
    return getProductInstanceImageUrl('pv-group.svg')
  }
  return undefined
})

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
  background: var(--vt-icon-frame-bg);
  border-radius: var(--vt-icon-frame-radius);
  color: var(--vt-text-regular);

  img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }

  .el-icon {
    font-size: 0.24rem;
  }

  &.device-glyph--preview {
    width: 100%;
    height: 100%;
    padding: 0.12rem;
    background: color-mix(in srgb, var(--vt-bg-muted) 70%, transparent);
    border-radius: var(--vt-radius-sm);
  }
}
</style>
