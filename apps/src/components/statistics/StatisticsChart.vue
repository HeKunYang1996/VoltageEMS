<template>
  <div class="statistics-chart" role="img" :aria-label="description">
    <MultiBarChart
      v-if="isBar"
      :x-axios-option="{ xAxiosData: labels }"
      :y-axios-option="{ yUnit: unit }"
      :series="series"
      :title="description"
      :tooltip-labels="tooltipLabels"
      :grid-config="grid"
      legend-type="scroll"
      :legend-top="0"
      :show-legend="showLegend ?? true"
      :enable-auto-scroll="false"
    />
    <LineChart
      v-else
      :x-axios-option="{ xAxiosData: labels }"
      :y-axios-option="{ yUnit: unit }"
      :series="series"
      :title="description"
      :tooltip-labels="tooltipLabels"
      :grid-config="grid"
      :y-min="unit === '%' ? 0 : undefined"
      :y-max="unit === '%' ? 100 : undefined"
      legend-type="scroll"
      :legend-top="0"
      :show-legend="showLegend ?? true"
      :legend-left="legendLeft"
      :smooth="false"
      :area-opacity="areaOpacity"
    />
  </div>
</template>
<script setup lang="ts">
import { computed } from 'vue'
import LineChart from '@/components/charts/lineChart.vue'
import MultiBarChart from '@/components/charts/MultiBarChar.vue'
export interface StatisticsChartSeries {
  name: string
  data: (number | null)[]
  color: string
  type?: 'bar' | 'line'
  stack?: string
}
const props = withDefaults(
  defineProps<{
    labels: string[]
    tooltipLabels?: string[]
    series: StatisticsChartSeries[]
    unit: string
    description: string
    showLegend?: boolean
    legendLeft?: number
    compact?: boolean
    areaOpacity?: number
    gridTop?: number
  }>(),
  { showLegend: true, compact: false, areaOpacity: 0.08 },
)
const isBar = computed(() => props.series.some((series) => series.type === 'bar'))
const grid = computed(() =>
  props.compact
    ? { left: 42, right: 12, top: 20, bottom: 26 }
    : { left: 50, right: 20, top: props.gridTop ?? 72, bottom: 30 },
)
</script>
<style scoped>
.statistics-chart {
  width: 100%;
  height: 100%;
  min-height: 220px;
}
</style>
