<template>
  <div class="statistics-donut" role="img" :aria-label="description">
    <DoughnutChart
      :series="series"
      :title="description"
      :radius="compact ? ['34%', '54%'] : ['42%', '64%']"
      :center="['50%', '56%']"
      label-position="outside"
      label-align-to="edge"
    />
    <div v-if="$slots.center" class="statistics-donut__center"><slot name="center" /></div>
  </div>
</template>
<script setup lang="ts">
import { computed } from 'vue'
import DoughnutChart from '@/components/charts/DoughnutChart.vue'
const props = defineProps<{
  items: { name: string; value: number; color: string }[]
  unit?: string
  description: string
  compact?: boolean
}>()
const series = computed(() =>
  props.items.filter((item) => item.value > 0).map((item) => ({ ...item, unit: props.unit })),
)
</script>
<style scoped>
.statistics-donut {
  position: relative;
  height: 310px;
  min-height: 250px;
  width: 100%;
}
.statistics-donut__center {
  position: absolute;
  top: 56%;
  left: 50%;
  transform: translate(-50%, -50%);
  display: flex;
  flex-direction: column;
  align-items: center;
  pointer-events: none;
  text-align: center;
}
</style>
