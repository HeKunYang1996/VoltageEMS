<template>
  <div class="line-chart">
    <div class="line-chart-container" ref="chartRef"></div>
    <div v-if="showToolbox" class="line-chart-toolbox">
      <div v-if="showFullScreen" class="line-chart-toolbox-item" role="button" tabindex="0" aria-label="Enlarge chart" title="Enlarge chart" @keydown.enter="handleFullScreen" @keydown.space.prevent="handleFullScreen" @click="handleFullScreen">
        <el-icon>
          <ZoomIn />
        </el-icon>
      </div>
      <div v-if="showDownload" class="line-chart-toolbox-item" role="button" tabindex="0" aria-label="Download chart data" title="Download chart data" @keydown.enter="handleExport" @keydown.space.prevent="handleExport" @click="handleExport">
        <el-icon>
          <Download />
        </el-icon>
      </div>
    </div>
    <FullSceenDialog
      ref="fullScreenDialogRef"
      :title="props.title || 'Line Chart Full Screen'"
      fullscreen
      :append-to-body="true"
      :modal-append-to-body="true"
      :close-on-click-modal="false"
    >
      <template #dialog-body>
        <div class="line-chart-full-screen">
          <div class="line-chart-full-screen__container" ref="fullScreenChartRef"></div>
        </div>
      </template>
    </FullSceenDialog>
  </div>
</template>

<script setup lang="ts">
import * as echarts from 'echarts/core'
import { LineChart, BarChart } from 'echarts/charts'
import {
  TooltipComponent,
  GridComponent,
  LegendComponent,
  DataZoomComponent,
  ToolboxComponent,
} from 'echarts/components'
import { SVGRenderer } from 'echarts/renderers'
import FullSceenDialog from '@/components/dialog/fullSceenDialog.vue'
import { ZoomIn, Download } from '@element-plus/icons-vue'
import * as XLSX from 'xlsx'
import { pxToResponsive } from '@/utils/responsive'
import { chartText, chartNumber } from '@/utils/chartText'
import { resolveGridConfig, type GridConfig } from '@/utils/chartGrid'
import { useEChart } from '@/composables/useEChart'
import { chartTheme } from '@/utils/cssVar'

const __chartTheme = computed(() => chartTheme())

echarts.use([
  LineChart,
  BarChart,
  TooltipComponent,
  GridComponent,
  LegendComponent,
  SVGRenderer,
  DataZoomComponent,
  ToolboxComponent,
])

// 定义数据类型
export interface SeriesData {
  name: string
  data: (number | null)[]
  color: string
}

export interface XAxisOption {
  xAxiosData: string[]
  xUnit?: string
}

export interface YAxisOption {
  yUnit?: string
}

export interface GridConfig {
  left?: number
  right?: number
  top?: number
  bottom?: number
}

const props = withDefaults(
  defineProps<{
    xAxiosOption: XAxisOption
    yAxiosOption: YAxisOption
    tooltipLabels?: string[]
    legendType?: 'plain' | 'scroll'
    legendLeft?: number
    legendTop?: number
    showLegend?: boolean
    yMin?: number
    yMax?: number
    series: SeriesData[]
    // Grid配置参数
    gridConfig?: GridConfig
    // 全屏模式Grid配置参数
    fullScreenGridConfig?: GridConfig
    // 按钮显示控制
    showToolbox?: boolean
    showFullScreen?: boolean
    showDownload?: boolean
    title?: string
    /** 进入视口后再初始化 ECharts，用于多图页面降低卡顿 */
    lazy?: boolean
    smooth?: boolean
    areaOpacity?: number
  }>(),
  {
    gridConfig: () => ({
      left: 0,
      right: 0,
      top: 45,
      bottom: 10,
    }),
    fullScreenGridConfig: () => ({
      left: 50,
      right: 50,
      top: 110,
      bottom: 50,
    }),
    showToolbox: true,
    showLegend: true,
    showFullScreen: true,
    showDownload: true,
    lazy: false,
    smooth: true,
  },
)

// 通用tooltip formatter，支持自定义大小
function customTooltipFormatter(
  params: any,
  sizeConfig: {
    width: number
    fontSize: number
    itemFontSize: number
    itemLineHeight: number
    dotSize: number
    gap: number
  },
) {
  const { width, fontSize, itemFontSize, itemLineHeight, dotSize, gap } = sizeConfig
  const name = chartText(props.tooltipLabels?.[params[0]?.dataIndex] ?? params[0]?.axisValueLabel ?? params[0]?.name ?? '')
  let html = `
    <div style="
      max-width:${width}px;
      display:flex;
      flex-direction:column;
      gap:${gap}px;
    ">
      <div style="
        color:rgba(255,255,255,0.85);
        font-size:${fontSize}px;
        font-family:Arimo;
        font-weight:600;
        width:100%;
        margin-bottom:${gap / 2}px;
      ">${name}</div>
  `
  params.forEach((item: any) => {
    html += `
      <div style="
        display:flex;
        align-items:center;
        justify-content:space-between;
        font-size:${itemFontSize}px;
        font-family:Arimo;
        color:rgba(255,255,255,0.85);
        line-height:${itemLineHeight}px;
        margin-bottom:${gap / 4}px;
        gap:${gap * 2}px;
      ">
        <div style="display:flex;align-items:center;gap:${gap / 2}px;">
          <span style="
            display:inline-block;
            width:${dotSize}px;
            height:${dotSize}px;
            border-radius:50%;
            background:${item.color};
            margin-right:${dotSize / 2}px;
          "></span>
          <span>${chartText(item.seriesName)}</span>
        </div>
        <div style="font-weight:600;">${chartNumber(item.value)}${props.yAxiosOption.yUnit ? ' ' + chartText(props.yAxiosOption.yUnit) : ''}</div>
      </div>
    `
  })
  html += '</div>'
  return html
}

function getGridConfig(isFullScreen: boolean) {
  return resolveGridConfig(isFullScreen, props.gridConfig, props.fullScreenGridConfig)
}

// 统一生成option的方法（使用 ECharts 原生百分比/固定 px）
function getChartOption({ isFullScreen = false }: { isFullScreen?: boolean }) {
  // 配置参数
  const xUnit = props.xAxiosOption.xUnit ?? ''
  const yUnit = props.yAxiosOption.yUnit ?? ''

  const tooltipSize = isFullScreen
    ? {
        width: pxToResponsive(300),
        fontSize: pxToResponsive(32),
        itemFontSize: pxToResponsive(24),
        itemLineHeight: pxToResponsive(32),
        dotSize: pxToResponsive(20),
        gap: pxToResponsive(16),
      }
    : {
        width: pxToResponsive(220),
        fontSize: pxToResponsive(14),
        itemFontSize: pxToResponsive(12),
        itemLineHeight: pxToResponsive(18),
        dotSize: pxToResponsive(8),
        gap: pxToResponsive(8),
      }

  // legend/grid/axis样式参数
  const legend = isFullScreen
    ? {
        icon: 'circle',
        show: props.showLegend ?? true,
        type: props.legendType ?? 'plain',
        orient: 'horizontal',
        right: pxToResponsive(120),
        top: pxToResponsive(48),
        itemWidth: pxToResponsive(20),
        itemHeight: pxToResponsive(20),
        itemGap: pxToResponsive(40),
        textStyle: {
          color: __chartTheme.value.textSecondary,
          fontSize: pxToResponsive(18),
          fontFamily: 'Arimo',
          fontWeight: 400,
        },
        data: props.series.map((s: SeriesData) => s.name),
      }
    : {
        icon: 'circle',
        show: props.showLegend ?? true,
        type: props.legendType ?? 'plain',
        orient: 'horizontal',
        right: 0,
        left: props.legendLeft === undefined ? undefined : pxToResponsive(props.legendLeft),
        top: pxToResponsive(props.legendTop ?? 10),
        itemWidth: pxToResponsive(12),
        itemHeight: pxToResponsive(12),
        itemGap: pxToResponsive(25),
        textStyle: {
          color: __chartTheme.value.textSecondary,
          fontSize: pxToResponsive(12),
          fontFamily: 'Arimo',
          fontWeight: 400,
        },
        data: props.series.map((s: SeriesData) => s.name),
      }

  const grid = getGridConfig(isFullScreen)

  const xAxis = isFullScreen
    ? {
        type: 'category',
        name: xUnit,
        nameTextStyle: {
          color: __chartTheme.value.textSecondary,
          fontFamily: 'Arimo',
          fontWeight: 400,
          fontSize: pxToResponsive(16),
          padding: [pxToResponsive(15), 0, 0, 0],
        },
        data: props.xAxiosOption.xAxiosData,
        axisTick: {
          alignWithLabel: true,
          lineStyle: { color: '#fff' },
        },
        axisLine: { show: false },
        axisLabel: {
          color: __chartTheme.value.textSecondary,
          fontFamily: 'Arimo',
          fontWeight: 400,
          fontSize: pxToResponsive(16),
        },
        splitLine: { show: false },
        boundaryGap: true,
      }
    : {
        type: 'category',
        name: xUnit,
        nameTextStyle: {
          color: __chartTheme.value.textSecondary,
          fontFamily: 'Arimo',
          fontWeight: 400,
          fontSize: pxToResponsive(12),
          padding: [pxToResponsive(10), 0, 0, 0],
        },
        data: props.xAxiosOption.xAxiosData,
        axisTick: {
          alignWithLabel: true,
          lineStyle: { color: '#fff' },
        },
        axisLine: { show: false },
        axisLabel: {
          color: __chartTheme.value.textSecondary,
          fontFamily: 'Arimo',
          fontWeight: 400,
          fontSize: pxToResponsive(12),
        },
        splitLine: { show: false },
        boundaryGap: true,
      }

  const yAxis = isFullScreen
    ? {
        type: 'value',
        minInterval: 0.01,
        min: props.yMin,
        max: props.yMax,
        name: yUnit,
        nameTextStyle: {
          color: __chartTheme.value.textSecondary,
          fontFamily: 'Arimo',
          fontWeight: 400,
          fontSize: pxToResponsive(16),
          align: 'right',
          padding: [0, pxToResponsive(12), 0, 0],
        },
        axisLine: { show: false },
        axisTick: { show: false },
        axisLabel: {
          formatter: (value: number) => chartNumber(value),
          color: __chartTheme.value.textSecondary,
          fontFamily: 'Arimo',
          fontWeight: 400,
          fontSize: pxToResponsive(16),
        },
        splitLine: {
          show: true,
          lineStyle: {
            color: '#fff',
            type: 'dashed',
            opacity: 0.2,
          },
        },
      }
    : {
        type: 'value',
        minInterval: 0.01,
        min: props.yMin,
        max: props.yMax,
        name: yUnit,
        nameTextStyle: {
          color: __chartTheme.value.textSecondary,
          fontFamily: 'Arimo',
          fontWeight: 400,
          fontSize: pxToResponsive(12),
          align: 'right',
          padding: [0, pxToResponsive(8), 0, 0],
        },
        axisLine: { show: false },
        axisTick: { show: false },
        axisLabel: {
          formatter: (value: number) => chartNumber(value),
          color: __chartTheme.value.textSecondary,
          fontFamily: 'Arimo',
          fontWeight: 400,
          fontSize: pxToResponsive(12),
        },
        splitLine: {
          show: true,
          lineStyle: {
            color: '#fff',
            type: 'dashed',
            opacity: 0.2,
          },
        },
      }

  // series
  const seriesData = [
    ...props.series.map((s: SeriesData) => ({
      name: s.name,
      type: 'line',
      data: s.data,
      smooth: props.smooth,
      symbol: 'circle',
      symbolSize: isFullScreen ? pxToResponsive(8) : pxToResponsive(0),
      areaStyle: props.areaOpacity === 0 ? undefined : props.areaOpacity === undefined ? {} : { opacity: props.areaOpacity },
      lineStyle: {
        color: s.color,
        width: isFullScreen ? pxToResponsive(6) : pxToResponsive(4),
      },
      itemStyle: {
        color: s.color,
        borderColor: s.color,
        borderWidth: isFullScreen ? pxToResponsive(3) : pxToResponsive(2),
      },
      emphasis: {
        focus: 'series',
        scale: false,
      },
      z: 1,
    })),
  ]

  // tooltip
  const tooltip = isFullScreen
    ? {
        trigger: 'axis',
        confine: true,
        backgroundColor: __chartTheme.value.tooltipBg,
        borderColor: __chartTheme.value.textFaint,
        borderWidth: pxToResponsive(2),
        padding: [pxToResponsive(30), pxToResponsive(40), pxToResponsive(30), pxToResponsive(40)],
        extraCssText: `
          border-radius: ${pxToResponsive(24)}px;
          box-shadow: 0 ${pxToResponsive(16)}px ${pxToResponsive(32)}px 0 rgba(0,0,0,0.15);
          max-width: ${pxToResponsive(500)}px;
        `,
        textStyle: {
          fontFamily: 'Arimo',
          fontWeight: 400,
          fontSize: pxToResponsive(24),
          color: __chartTheme.value.textMuted,
          lineHeight: pxToResponsive(32),
        },
        axisPointer: {
          type: 'shadow',
          shadowStyle: {
            color: __chartTheme.value.gridFill,
          },
          lineStyle: {
            width: pxToResponsive(2),
          },
        },
        formatter: (params: any) => customTooltipFormatter(params, tooltipSize),
      }
    : {
        trigger: 'axis',
        confine: true,
        backgroundColor: __chartTheme.value.tooltipBg,
        borderColor: __chartTheme.value.textFaint,
        borderWidth: pxToResponsive(1),
        padding: [pxToResponsive(10), pxToResponsive(16), pxToResponsive(10), pxToResponsive(16)],
        extraCssText: `
          border-radius: ${pxToResponsive(8)}px;
          box-shadow: 0 ${pxToResponsive(4)}px ${pxToResponsive(16)}px 0 rgba(0,0,0,0.12);
          max-width: ${pxToResponsive(220)}px;
        `,
        textStyle: {
          fontFamily: 'Arimo',
          fontWeight: 400,
          fontSize: pxToResponsive(12),
          color: __chartTheme.value.textMuted,
          lineHeight: pxToResponsive(18),
        },
        axisPointer: {
          type: 'shadow',
          shadowStyle: {
            color: __chartTheme.value.gridFill,
          },
          lineStyle: {
            width: pxToResponsive(1),
          },
        },
        formatter: (params: any) => customTooltipFormatter(params, tooltipSize),
      }
  const dataZoom = [
    {
      type: 'inside',
      show: true,
    },
  ]
  const toolbox = isFullScreen
    ? {
        itemSize: 20,
        itemGap: 26,
        // 必须为正数：ECharts 画布会裁切超出部分，负值会让图标被切掉
        top: 8,
        right: 40,
        iconStyle: {
          borderColor: '#fff',
          borderWidth: 1,
        },
        emphasis: {
          iconStyle: {
            borderColor: '#fff',
            borderWidth: 1,
          },
        },
        textStyle: {
          fontFamily: 'Arimo',
          fontWeight: 400,
          fontSize: 12,
          color: __chartTheme.value.textPrimary,
        },
        feature: {
          myDownload: {
            show: true,
            title: '',
            icon: 'path:// M160 832h704a32 32 0 1 1 0 64H160a32 32 0 1 1 0-64m384-253.696 236.288-236.352 45.248 45.248L508.8 704 192 387.2l45.248-45.248L480 584.704V128h64z',
            onclick: handleExport,
            iconStyle: {
              color: '#fff',
            },
          },
        },
      }
    : {}
  return {
    legend,
    grid,
    tooltip,
    dataZoom,
    xAxis,
    yAxis,
    toolbox,
    series: seriesData,
  }
}

// 图表实例生命周期（初始化 / resize / 全屏 / 侧边栏折叠重建）统一交给 useEChart。
// autoInit: false 让本组件自行控制首次初始化时机（懒加载分支）。
const {
  chartRef,
  fullScreenChartRef,
  fullScreenDialogRef,
  chartInstance,
  initChart,
  handleFullScreen,
} = useEChart({
  getOption: ({ isFullScreen }) => getChartOption({ isFullScreen }),
  autoInit: false,
})

let lazyObserver: IntersectionObserver | null = null
const setupLazyObserver = () => {
  if (!props.lazy || !chartRef.value || lazyObserver) return
  lazyObserver = new IntersectionObserver(
    (entries) => {
      const entry = entries[0]
      if (!entry?.isIntersecting) return
      initChart()
      lazyObserver?.disconnect()
      lazyObserver = null
    },
    { rootMargin: '80px' },
  )
  lazyObserver.observe(chartRef.value)
}

const handleExport = () => {
  // 准备导出数据
  const exportData: (string | number)[][] = []

  // 添加表头
  const headers: (string | number)[] = [
    'time',
    ...props.series.map(
      (s: SeriesData) =>
        `${s.name}${props.yAxiosOption.yUnit ? ' (' + props.yAxiosOption.yUnit + ')' : ''}`,
    ),
  ]
  exportData.push(headers)

  // 添加数据
  props.xAxiosOption.xAxiosData.forEach((time: string, index: number) => {
    const row: (string | number)[] = [props.tooltipLabels?.[index] ?? time]
    props.series.forEach((series: SeriesData) => {
      row.push(series.data[index] ?? '')
    })
    exportData.push(row)
  })

  // 创建工作簿
  const wb = XLSX.utils.book_new()
  const ws = XLSX.utils.aoa_to_sheet(exportData)

  // 添加工作表到工作簿
  XLSX.utils.book_append_sheet(wb, ws, 'line_chart_data')

  // 生成文件名
  const fileName = `line_chart_data_${new Date().toISOString().slice(0, 10)}.xlsx`

  // 导出文件
  XLSX.writeFile(wb, fileName)
}

// 折叠重建由 useEChart 统一处理（重建而非仅 resize，保证 grid 边距按新容器宽度重算）

watch(
  () => [props.xAxiosOption.xAxiosData, props.series, props.yAxiosOption.yUnit, props.tooltipLabels, props.legendType, props.legendLeft, props.showLegend, props.yMin, props.yMax, props.smooth, props.areaOpacity],
  () => {
    if (props.lazy && !chartInstance.value) return
    initChart()
  },
  { deep: true },
)

// 懒加载时由 IntersectionObserver 决定首次初始化时机，故 autoInit 设为 false
onMounted(() => {
  if (props.lazy) {
    setupLazyObserver()
  } else {
    initChart()
  }
})

onBeforeUnmount(() => {
  lazyObserver?.disconnect()
  lazyObserver = null
})
</script>

<style scoped lang="scss">
.line-chart {
  width: 100%;
  height: 100%;
  position: relative;

  .line-chart-container {
    width: 100%;
    height: 100%;
  }

  .line-chart-toolbox {
    position: absolute;
    top: -0.2rem;
    right: 0;
    display: flex;
    align-items: center;
    gap: 0.2rem;

    .line-chart-toolbox-item {
      width: 0.14rem;
      height: 0.14rem;
      cursor: pointer;
    }
  }
}

// 全屏图表样式
.line-chart-full-screen {
  width: 100%;
  height: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
  background: #212c49;
  overflow: hidden;

  .line-chart-full-screen__container {
    width: 100%;
    height: calc(100vh - 1.1rem);
    overflow: hidden;
  }
}
</style>
