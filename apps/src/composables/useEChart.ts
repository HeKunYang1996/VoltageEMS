import { shallowRef, watch, nextTick, onMounted, onBeforeUnmount, type Ref } from 'vue'
import * as echarts from 'echarts/core'
import { useGlobalStore } from '@/stores/global'

/** initChart / initFullScreenChart 时传入的上下文 */
export interface EChartRenderContext {
  isFullScreen: boolean
}

export interface UseEChartOptions {
  /**
   * 返回当前图表的 option。
   * 必须传函数而非值，保证每次重绘都读到最新的 props。
   */
  getOption: (ctx: EChartRenderContext) => Record<string, unknown>
  /**
   * resize 延迟（毫秒），默认 300。
   * 传 0 表示同步执行 resize（不需要等待布局稳定时使用）。
   */
  resizeDelay?: number
  /** 是否在侧边栏折叠后重建图表，默认 true */
  watchSidebarCollapse?: boolean
  /**
   * 是否在 onMounted 时自动初始化主图表，默认 true。
   * 传 false 时由调用方自行决定初始化时机（如懒加载用 IntersectionObserver）。
   */
  autoInit?: boolean
  /** 图表每次初始化完成后的钩子（普通与全屏都会触发） */
  onAfterInit?: (instance: echarts.ECharts, ctx: EChartRenderContext) => void
}

export interface UseEChartReturn {
  chartRef: Ref<HTMLDivElement | null>
  fullScreenChartRef: Ref<HTMLDivElement | null>
  fullScreenDialogRef: Ref<{ dialogVisible: boolean } | undefined>
  chartInstance: Ref<echarts.ECharts | null>
  fullScreenChartInstance: Ref<echarts.ECharts | null>
  initChart: () => void
  initFullScreenChart: () => void
  handleFullScreen: () => void
  resizeChart: () => void
  resizeFullScreenChart: () => void
}

/** 全屏对话框打开后等待 DOM 布局的时间 */
const FULLSCREEN_INIT_DELAY = 100
/** 侧边栏折叠动画结束后再重建图表（与过渡动画时长对齐） */
const COLLAPSE_REBUILD_DELAY = 300

/**
 * ECharts 实例生命周期管理。
 *
 * 统一收敛此前散落在 8 个图表组件里的重复逻辑：
 * - 普通 / 全屏两个实例的创建、重建、销毁
 * - window resize 监听（成对注册，卸载时清理）
 * - 侧边栏折叠后重建（保证 grid 边距按新容器宽度重算）
 * - 全屏对话框的打开与延迟初始化
 *
 * 实例统一采用 recreate 策略：每次初始化前先 dispose 旧实例，
 * 避免复用实例时旧 series / option 残留在新数据上。
 */
export function useEChart(options: UseEChartOptions): UseEChartReturn {
  const {
    getOption,
    resizeDelay = 300,
    watchSidebarCollapse = true,
    autoInit = true,
    onAfterInit,
  } = options

  const globalStore = useGlobalStore()

  const chartRef = shallowRef<HTMLDivElement | null>(null)
  const fullScreenChartRef = shallowRef<HTMLDivElement | null>(null)
  const fullScreenDialogRef = shallowRef<{ dialogVisible: boolean }>()
  const chartInstance = shallowRef<echarts.ECharts | null>(null)
  const fullScreenChartInstance = shallowRef<echarts.ECharts | null>(null)

  /** 挂起的定时器，卸载时统一清理，避免回调操作已销毁实例 */
  const pendingTimers = new Set<ReturnType<typeof setTimeout>>()

  const schedule = (delay: number, fn: () => void) => {
    if (delay <= 0) {
      fn()
      return
    }
    const timer = setTimeout(() => {
      pendingTimers.delete(timer)
      fn()
    }, delay)
    pendingTimers.add(timer)
  }

  const disposeChart = () => {
    if (chartInstance.value) {
      chartInstance.value.dispose()
      chartInstance.value = null
    }
  }

  const disposeFullScreenChart = () => {
    if (fullScreenChartInstance.value) {
      fullScreenChartInstance.value.dispose()
      fullScreenChartInstance.value = null
    }
  }

  const initChart = () => {
    if (!chartRef.value) return
    disposeChart()
    const instance = echarts.init(chartRef.value, undefined, { renderer: 'svg' })
    chartInstance.value = instance
    instance.setOption(getOption({ isFullScreen: false }), { notMerge: true })
    onAfterInit?.(instance, { isFullScreen: false })
  }

  const initFullScreenChart = () => {
    if (!fullScreenChartRef.value) return
    disposeFullScreenChart()
    const instance = echarts.init(fullScreenChartRef.value, undefined, { renderer: 'svg' })
    fullScreenChartInstance.value = instance
    instance.setOption(getOption({ isFullScreen: true }), { notMerge: true })
    onAfterInit?.(instance, { isFullScreen: true })
  }

  const handleFullScreen = () => {
    if (!fullScreenDialogRef.value) return
    fullScreenDialogRef.value.dialogVisible = true
    nextTick(() => {
      schedule(FULLSCREEN_INIT_DELAY, initFullScreenChart)
    })
  }

  const resizeChart = () => {
    schedule(resizeDelay, () => {
      const instance = chartInstance.value
      if (!instance) return
      instance.setOption(getOption({ isFullScreen: false }), { notMerge: true })
      instance.resize()
    })
  }

  const resizeFullScreenChart = () => {
    if (!fullScreenChartInstance.value || !fullScreenDialogRef.value?.dialogVisible) return
    schedule(resizeDelay, () => {
      const instance = fullScreenChartInstance.value
      if (!instance) return
      instance.setOption(getOption({ isFullScreen: true }), { notMerge: true })
      instance.resize()
    })
  }

  if (watchSidebarCollapse) {
    watch(
      () => globalStore.isCollapse,
      () => {
        // 折叠有 CSS 过渡，等布局稳定后再重建，否则读到的是过渡中的宽度
        nextTick(() => {
          schedule(COLLAPSE_REBUILD_DELAY, initChart)
        })
      },
    )
  }

  onMounted(() => {
    if (autoInit) initChart()
    window.addEventListener('resize', resizeChart)
    window.addEventListener('resize', resizeFullScreenChart)
  })

  onBeforeUnmount(() => {
    pendingTimers.forEach((timer) => clearTimeout(timer))
    pendingTimers.clear()
    window.removeEventListener('resize', resizeChart)
    window.removeEventListener('resize', resizeFullScreenChart)
    disposeChart()
    disposeFullScreenChart()
  })

  return {
    chartRef,
    fullScreenChartRef,
    fullScreenDialogRef,
    chartInstance,
    fullScreenChartInstance,
    initChart,
    initFullScreenChart,
    handleFullScreen,
    resizeChart,
    resizeFullScreenChart,
  }
}
