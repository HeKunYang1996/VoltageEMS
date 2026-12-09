<template>
  <div class="statistics-combo-chart" role="img" :aria-label="description">
    <LineAndBarChart
      :x-axios-option="{ xAxiosData: labels }"
      :y-axios-option="{ yUnit: [unit, '%'] }"
      :tooltip-labels="tooltipLabels"
      :line-series="lines.map((series) => ({ ...series, type: 'line' as const }))"
      :bar-series="bars.map((series) => ({ ...series, type: 'bar' as const }))"
      :right-min="0"
      :right-max="100"
      :stack-bars="stackBars"
      :smooth="false"
      combined-legend
      :legend-top="0"
      :enable-auto-scroll="false"
      :grid-config="{ left: 45, right: 45, top: 72, bottom: 30 }"
      :title="description"
    />
  </div>
</template>
<script setup lang="ts">
import LineAndBarChart from '@/components/charts/LineAndBarChart.vue'
import type { StatisticsChartSeries } from './StatisticsChart.vue'
withDefaults(
  defineProps<{
    labels: string[]
    tooltipLabels: string[]
    lines: StatisticsChartSeries[]
    bars: StatisticsChartSeries[]
    /** Left-axis unit for the bars; the right axis is always %. */
    unit?: string
    stackBars?: boolean
    description?: string
  }>(),
  { unit: 'kW', stackBars: false, description: 'Storage charge/discharge power and SOC' },
)
</script>
<style scoped>
.statistics-combo-chart {
  height: 310px;
  min-height: 250px;
  width: 100%;
}
</style>
