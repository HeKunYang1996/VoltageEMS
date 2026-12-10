<template>
  <div ref="element" class="forecast-power-chart" role="img" :aria-label="description"></div>
</template>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import * as echarts from 'echarts/core'
import { LineChart } from 'echarts/charts'
import {
  GridComponent,
  TooltipComponent,
  MarkLineComponent,
  MarkAreaComponent,
} from 'echarts/components'
import { SVGRenderer } from 'echarts/renderers'
import { formatForecastTime, type ForecastChartPoint } from '@/utils/forecast'

echarts.use([
  LineChart,
  GridComponent,
  TooltipComponent,
  MarkLineComponent,
  MarkAreaComponent,
  SVGRenderer,
])
const props = defineProps<{
  points: ForecastChartPoint[]
  timeZone: string
  boundary?: string
  description: string
}>()
const element = ref<HTMLDivElement>()
let chart: echarts.ECharts | undefined
let observer: ResizeObserver | undefined
const labels = computed(() =>
  props.points.map((point) => formatForecastTime(point.ts, props.timeZone, 'time')),
)

function render() {
  if (!chart) return
  const boundaryIndex = props.points.findIndex((point) => point.ts === props.boundary)
  chart.setOption(
    {
      animation: false,
      textStyle: { fontFamily: 'Arimo, sans-serif' },
      grid: { left: 48, right: 20, top: 26, bottom: 42 },
      tooltip: {
        trigger: 'axis',
        renderMode: 'richText',
        backgroundColor: '#17233d',
        borderColor: '#53688b',
        textStyle: { color: '#fff', fontSize: 12 },
        formatter: (items: unknown) => {
          const list = items as { dataIndex: number }[]
          const point = props.points[list[0]?.dataIndex ?? -1]
          if (!point) return ''
          const number = (value: number | null) =>
            value == null ? 'Unavailable' : value.toFixed(1) + ' kW'
          return [
            formatForecastTime(point.ts, props.timeZone),
            'Forecast   ' + number(point.predictedKw),
            'Actual       ' + number(point.actualKw),
          ].join('\n')
        },
      },
      xAxis: {
        type: 'category',
        boundaryGap: false,
        data: props.points.map((point) => point.ts),
        axisLine: { lineStyle: { color: '#53688b' } },
        axisTick: { show: false },
        axisLabel: {
          color: '#a6b6d2',
          fontSize: 11,
          hideOverlap: true,
          interval: 4,
          formatter: (_value: string, index: number) => labels.value[index],
        },
      },
      yAxis: {
        type: 'value',
        min: 0,
        name: 'kW',
        nameTextStyle: { color: '#a6b6d2', padding: [0, 25, 0, 0] },
        axisLabel: { color: '#a6b6d2', fontSize: 11 },
        splitLine: { lineStyle: { color: 'rgba(148,166,197,0.14)', type: 'dashed' } },
      },
      series: [
        {
          name: 'Forecast',
          type: 'line',
          showSymbol: false,
          connectNulls: false,
          data: props.points.map((point) => point.predictedKw),
          lineStyle: { color: '#ff8733', width: 2.5, type: 'dashed' },
          itemStyle: { color: '#ff8733' },
          markLine:
            boundaryIndex >= 0
              ? {
                  symbol: 'none',
                  lineStyle: { color: '#a6b6d2', type: 'dashed', width: 1 },
                  label: {
                    formatter: 'Now',
                    color: '#d7deed',
                    fontSize: 11,
                    position: 'insideEndTop',
                  },
                  data: [{ xAxis: props.boundary }],
                }
              : undefined,
          markArea:
            boundaryIndex >= 0
              ? {
                  silent: true,
                  itemStyle: { color: 'rgba(255,135,51,0.035)' },
                  data: [
                    [
                      { xAxis: props.boundary },
                      { xAxis: props.points[props.points.length - 1]?.ts },
                    ],
                  ],
                }
              : undefined,
        },
        {
          name: 'Actual',
          type: 'line',
          showSymbol: false,
          connectNulls: false,
          data: props.points.map((point) => point.actualKw),
          lineStyle: { color: '#69cbff', width: 2.5 },
          itemStyle: { color: '#69cbff' },
        },
      ],
    },
    { notMerge: true },
  )
}

watch(() => [props.points, props.timeZone, props.boundary], render, { deep: true })
onMounted(() => {
  if (!element.value) return
  chart = echarts.init(element.value, undefined, { renderer: 'svg' })
  render()
  observer = new ResizeObserver(() => chart?.resize())
  observer.observe(element.value)
})
onBeforeUnmount(() => {
  observer?.disconnect()
  chart?.dispose()
})
</script>

<style scoped lang="scss">
.forecast-power-chart {
  width: 100%;
  height: 2.55rem;
  min-height: 210px;
}
</style>
