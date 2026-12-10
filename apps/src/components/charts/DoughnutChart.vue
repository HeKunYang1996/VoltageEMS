<template>
  <div class="doughnut-chart">
    <div class="doughnut-chart-container" ref="chartRef"></div>
    <div v-if="showToolbox" class="doughnut-chart-toolbox">
      <div v-if="showFullScreen" class="doughnut-chart-toolbox-item" role="button" tabindex="0" aria-label="Enlarge chart" title="Enlarge chart" @keydown.enter="handleFullScreen" @keydown.space.prevent="handleFullScreen" @click="handleFullScreen">
        <el-icon>
          <ZoomIn />
        </el-icon>
      </div>
      <div v-if="showDownload" class="doughnut-chart-toolbox-item" role="button" tabindex="0" aria-label="Download chart data" title="Download chart data" @keydown.enter="handleExport" @keydown.space.prevent="handleExport" @click="handleExport">
        <el-icon>
          <Download />
        </el-icon>
      </div>
    </div>
    <FullSceenDialog
      ref="fullScreenDialogRef"
      :title="props.title || 'Doughnut Chart Full Screen'"
      fullscreen
      :append-to-body="true"
      :modal-append-to-body="true"
      :close-on-click-modal="false"
    >
      <template #dialog-body>
        <div class="doughnut-chart-full-screen">
          <div class="doughnut-chart-full-screen__container" ref="fullScreenChartRef"></div>
        </div>
      </template>
    </FullSceenDialog>
  </div>
</template>

<script setup lang="ts">
import * as echarts from 'echarts/core'
import { PieChart } from 'echarts/charts'
import { TooltipComponent, LegendComponent, TitleComponent } from 'echarts/components'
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

echarts.use([PieChart, TooltipComponent, LegendComponent, TitleComponent, SVGRenderer])

// 定义数据类型
interface SeriesData {
  name: string
  value: number
  color: string
  unit?: string
}

const props = withDefaults(
  defineProps<{
    series: SeriesData[]
    title?: string
    radius?: [string, string] // 内半径和外半径，如 ['40%', '70%']
    labelPosition?: 'inside' | 'outside'
    labelAlignTo?: 'none' | 'edge' | 'labelLine'
    center?: [string, string] // 圆心位置，如 ['50%', '50%']
    // Grid配置参数
    gridConfig?: GridConfig
    // 全屏模式Grid配置参数
    fullScreenGridConfig?: GridConfig
    // 按钮显示控制
    showToolbox?: boolean
    showFullScreen?: boolean
    showDownload?: boolean
  }>(),
  {
    gridConfig: () => ({
      left: 0,
      right: 0,
      top: 100,
      bottom: 0,
    }),
    fullScreenGridConfig: () => ({
      left: 50,
      right: 50,
      top: 80,
      bottom: 50,
    }),
    showToolbox: true,
    showFullScreen: true,
    showDownload: true,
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
  const name = chartText(params.name)
  const value = chartNumber(params.value)
  const percent = chartNumber(params.percent)
  const unit = params.data.unit ? ' ' + chartText(params.data.unit) : ''
  const html = `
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
            background:${params.color};
            margin-right:${dotSize / 2}px;
          "></span>
          <span>Value</span>
        </div>
        <div style="font-weight:600;">${value}${unit}</div>
      </div>
      <div style="
        display:flex;
        align-items:center;
        justify-content:space-between;
        font-size:${itemFontSize}px;
        font-family:Arimo;
        color:rgba(255,255,255,0.85);
        line-height:${itemLineHeight}px;
        gap:${gap * 2}px;
      ">
        <span>Proportion</span>
        <div style="font-weight:600;">${percent}%</div>
      </div>
    </div>
  `
  return html
}

function getGridConfig(isFullScreen: boolean) {
  return resolveGridConfig(isFullScreen, props.gridConfig, props.fullScreenGridConfig)
}
// 统一生成option的方法
function getChartOption({ isFullScreen = false }: { isFullScreen?: boolean }) {
  // 获取配置参数，使用默认值
  const radius = props.radius || ['40%', '70%']
  // 普通预览时把饼图中心下移，为顶部图例和标签留出足够空间
  const center = props.center || (isFullScreen ? ['50%', '50%'] : ['50%', '60%'])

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
        show: true,
        type: 'plain',
        orient: 'horizontal',
        right: pxToResponsive(50),
        top: pxToResponsive(50),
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
        show: true,
        type: 'plain',
        orient: 'horizontal',
        right: 0,
        top: pxToResponsive(10),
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
  //
  // tooltip
  const tooltip = isFullScreen
    ? {
        trigger: 'item',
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
        formatter: (params: any) => customTooltipFormatter(params, tooltipSize),
      }
    : {
        trigger: 'item',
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
        formatter: (params: any) => customTooltipFormatter(params, tooltipSize),
      }

  const titleConfig = isFullScreen
    ? {
        left: 'center',
        top: pxToResponsive(20),
        textStyle: {
          color: 'rgba(255, 255, 255, 0.8)',
          fontFamily: 'Arimo',
          fontWeight: 500,
          fontSize: pxToResponsive(24),
        },
      }
    : {
        left: 'center',
        top: pxToResponsive(10),
        textStyle: {
          color: 'rgba(255, 255, 255, 0.8)',
          fontFamily: 'Arimo',
          fontWeight: 500,
          fontSize: pxToResponsive(14),
        },
      }

  const series = [
    {
      type: 'pie',
      radius: radius,
      center: center,
      data: props.series.map((s: SeriesData) => ({
        name: s.name,
        value: s.value,
        unit: s.unit ?? '',
        itemStyle: {
          color: s.color,
        },
      })),
      label: {
        show: true,
        position: props.labelPosition ?? 'outside',
        alignTo: props.labelAlignTo ?? 'none',
        edgeDistance: pxToResponsive(8),
        distanceToLabelLine: props.labelAlignTo === 'edge' ? pxToResponsive(3) : 5,
        formatter: props.labelPosition === 'inside' ? '{d}%' : '{b}\n{d}%',
        color: 'rgba(255, 255, 255, 0.8)',
        fontSize: isFullScreen ? pxToResponsive(20) : pxToResponsive(12),
        fontFamily: 'Arimo',
        fontWeight: 400,
      },
      labelLine: {
        show: props.labelPosition !== 'inside',
        length: props.labelAlignTo === 'edge' ? pxToResponsive(8) : 15,
        length2: props.labelAlignTo === 'edge' ? pxToResponsive(8) : 15,
        lineStyle: {
          color: 'rgba(255, 255, 255, 0.3)',
          width: isFullScreen ? pxToResponsive(2) : pxToResponsive(1),
        },
      },
      emphasis: {
        scale: true,
        scaleSize: isFullScreen ? pxToResponsive(8) : pxToResponsive(5),
        label: {
          fontSize: isFullScreen ? pxToResponsive(24) : pxToResponsive(14),
          fontWeight: 600,
        },
      },
      animationType: 'scale',
      animationEasing: 'elasticOut',
      animationDelay: (_idx: number) => Math.random() * 200,
    },
  ]
  const toolbox = isFullScreen
    ? {
        itemSize: pxToResponsive(20),
        itemGap: pxToResponsive(26),
        // 必须为正数：ECharts 画布会裁切超出部分，负值会让图标被切掉
        top: pxToResponsive(8),
        right: pxToResponsive(40),
        iconStyle: {
          // color: '#fff',
          borderColor: '#fff',
          borderWidth: pxToResponsive(1),
        },
        emphasis: {
          iconStyle: {
            // color: '#fff',
            borderColor: '#fff',
            borderWidth: pxToResponsive(1),
          },
        },
        textStyle: {
          fontFamily: 'Arimo',
          fontWeight: 400,
          fontSize: pxToResponsive(12),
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
          // saveAsImage: {
          //   pixelRatio: 2
          // }
        },
      }
    : {}
  return {
    title: titleConfig,
    grid,
    legend,
    toolbox,
    tooltip,
    series,
  }
}

// 图表实例生命周期（初始化 / resize / 全屏 / 侧边栏折叠重建）统一交给 useEChart
const {
  chartRef,
  fullScreenChartRef,
  fullScreenDialogRef,
  initChart,
  handleFullScreen,
} = useEChart({
  getOption: ({ isFullScreen }) => getChartOption({ isFullScreen }),
})

const handleExport = () => {
  // 准备导出数据
  const exportData: (string | number)[][] = []

  // 添加表头
  const headers: (string | number)[] = ['name', 'value', 'percentage']
  exportData.push(headers)

  // 计算总数用于计算百分比
  const total = props.series.reduce((sum: number, item: SeriesData) => sum + item.value, 0)

  // 添加数据
  props.series.forEach((item: SeriesData) => {
    const percentage = total > 0 ? ((item.value / total) * 100).toFixed(2) : '0.00'
    exportData.push([item.name, item.value, `${percentage}%`])
  })

  // 创建工作簿
  const wb = XLSX.utils.book_new()
  const ws = XLSX.utils.aoa_to_sheet(exportData)

  // 添加工作表到工作簿
  XLSX.utils.book_append_sheet(wb, ws, 'doughnut_chart_data')

  // 生成文件名
  const fileName = `doughnut_chart_data_${new Date().toISOString().slice(0, 10)}.xlsx`

  // 导出文件
  XLSX.writeFile(wb, fileName)
}

watch(
  () => [props.series, props.title, props.radius, props.center, props.labelPosition, props.labelAlignTo],
  () => {
    initChart()
  },
  { deep: true },
)
</script>

<style scoped lang="scss">
.doughnut-chart {
  width: 100%;
  height: 100%;
  position: relative;

  .doughnut-chart-container {
    width: 100%;
    height: 100%;
  }

  .doughnut-chart-toolbox {
    position: absolute;
    top: -0.2rem;
    right: 0;
    display: flex;
    align-items: center;
    gap: 0.2rem;

    .doughnut-chart-toolbox-item {
      width: 0.14rem;
      height: 0.14rem;
      cursor: pointer;
    }
  }
}

// 全屏图表样式
.doughnut-chart-full-screen {
  width: 100%;
  height: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
  background: #212c49;
  overflow: hidden;

  .doughnut-chart-full-screen__container {
    width: 100%;
    height: calc(100vh - 1.1rem);
    overflow: hidden;
  }
}
</style>
