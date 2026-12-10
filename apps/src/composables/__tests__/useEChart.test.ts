import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, nextTick, reactive } from 'vue'
import { mount } from '@vue/test-utils'

const mocks = vi.hoisted(() => ({
  // 必须是响应式对象，composable 内部 watch 依赖它
  global: { isCollapse: false } as { isCollapse: boolean },
  instances: [] as Array<{
    setOption: ReturnType<typeof vi.fn>
    resize: ReturnType<typeof vi.fn>
    dispose: ReturnType<typeof vi.fn>
  }>,
}))

// 单例代理：每次 useGlobalStore() 返回同一响应式对象，否则 watch 捕获不到变更
let globalProxy: { isCollapse: boolean } | null = null

vi.mock('@/stores/global', () => ({
  useGlobalStore: () => {
    if (!globalProxy) globalProxy = reactive(mocks.global)
    return globalProxy
  },
}))

vi.mock('echarts/core', () => {
  const init = vi.fn(() => {
    const instance = {
      setOption: vi.fn(),
      resize: vi.fn(),
      dispose: vi.fn(),
    }
    mocks.instances.push(instance)
    return instance
  })
  return { init, use: vi.fn() }
})

import * as echarts from 'echarts/core'
import { useEChart } from '../useEChart'

/** 挂载一个仅用于承载 composable 的空组件 */
const mountedWrappers: Array<{ unmount: () => void }> = []

const mountComposable = <T,>(setup: () => T) => {
  let exposed!: T
  const wrapper = mount(
    defineComponent({
      setup() {
        exposed = setup()
        return () => h('div', { class: 'host' }, [h('div', { class: 'main' }), h('div', { class: 'full' })])
      },
    }),
  )
  mountedWrappers.push(wrapper)
  return { wrapper, api: exposed }
}

const getLastInstance = () => mocks.instances[mocks.instances.length - 1]

describe('useEChart', () => {
  beforeEach(() => {
    mocks.global.isCollapse = false
    mocks.instances.length = 0
    vi.mocked(echarts.init).mockClear()
    vi.useFakeTimers()
  })

  afterEach(() => {
    // 卸载所有用例挂载的组件，避免残留的 watch 影响后续计数
    while (mountedWrappers.length) {
      mountedWrappers.pop()!.unmount()
    }
    vi.useRealTimers()
    vi.restoreAllMocks()
  })

  it('onMounted 时初始化主图表，getOption 收到 isFullScreen: false', async () => {
    const getOption = vi.fn(() => ({ series: [] }))
    const { api } = mountComposable(() => useEChart({ getOption }))

    // 手动把 ref 指向真实 DOM 元素（模板里没有真实 ref 绑定）
    api.chartRef.value = document.createElement('div')
    await nextTick()
    api.initChart()

    expect(echarts.init).toHaveBeenCalled()
    expect(getOption).toHaveBeenCalledWith({ isFullScreen: false })
    expect(getLastInstance().setOption).toHaveBeenCalledWith(
      { series: [] },
      { notMerge: true },
    )
  })

  it('重复 initChart 会 dispose 旧实例（recreate 策略）', async () => {
    const { api } = mountComposable(() => useEChart({ getOption: () => ({}) }))
    api.chartRef.value = document.createElement('div')
    await nextTick()

    api.initChart()
    const first = getLastInstance()
    api.initChart()
    const second = getLastInstance()

    expect(first.dispose).toHaveBeenCalledTimes(1)
    expect(second).not.toBe(first)
  })

  it('autoInit: false 时不在挂载阶段自动初始化', async () => {
    mountComposable(() =>
      useEChart({ getOption: () => ({}), autoInit: false }),
    )
    await nextTick()
    expect(echarts.init).not.toHaveBeenCalled()
  })

  it('handleFullScreen 打开对话框并在延迟后初始化全屏实例', async () => {
    const getOption = vi.fn(() => ({}))
    const { api } = mountComposable(() => useEChart({ getOption }))
    api.chartRef.value = document.createElement('div')
    api.fullScreenChartRef.value = document.createElement('div')
    api.fullScreenDialogRef.value = { dialogVisible: false }
    await nextTick()

    api.handleFullScreen()
    expect(api.fullScreenDialogRef.value?.dialogVisible).toBe(true)

    // nextTick + 100ms 延迟后才初始化全屏图表
    await vi.advanceTimersByTimeAsync(150)
    expect(getOption).toHaveBeenCalledWith({ isFullScreen: true })
  })

  it('resizeChart 在 resizeDelay 后重设 option 并 resize', async () => {
    const getOption = vi.fn(() => ({}))
    const { api } = mountComposable(() => useEChart({ getOption }))
    api.chartRef.value = document.createElement('div')
    await nextTick()
    api.initChart()

    const instance = getLastInstance()
    instance.setOption.mockClear()
    instance.resize.mockClear()

    api.resizeChart()
    expect(instance.resize).not.toHaveBeenCalled()

    await vi.advanceTimersByTimeAsync(350)
    expect(instance.setOption).toHaveBeenCalledWith({}, { notMerge: true })
    expect(instance.resize).toHaveBeenCalled()
  })

  it('resizeDelay: 0 时同步执行 resize', async () => {
    const { api } = mountComposable(() =>
      useEChart({ getOption: () => ({}), resizeDelay: 0 }),
    )
    api.chartRef.value = document.createElement('div')
    await nextTick()
    api.initChart()

    const instance = getLastInstance()
    instance.resize.mockClear()

    api.resizeChart()
    expect(instance.resize).toHaveBeenCalled()
  })

  it('resizeFullScreenChart 仅在对话框可见时生效', async () => {
    const { api } = mountComposable(() => useEChart({ getOption: () => ({}) }))
    api.fullScreenChartRef.value = document.createElement('div')
    await nextTick()
    api.initFullScreenChart()

    const instance = getLastInstance()
    instance.resize.mockClear()

    // 对话框不可见：跳过
    api.fullScreenDialogRef.value = { dialogVisible: false }
    api.resizeFullScreenChart()
    await vi.advanceTimersByTimeAsync(350)
    expect(instance.resize).not.toHaveBeenCalled()

    // 对话框可见：执行
    api.fullScreenDialogRef.value = { dialogVisible: true }
    api.resizeFullScreenChart()
    await vi.advanceTimersByTimeAsync(350)
    expect(instance.resize).toHaveBeenCalled()
  })

  it('卸载后移除 resize 监听并 dispose 实例', async () => {
    const removeSpy = vi.spyOn(window, 'removeEventListener')
    const { wrapper, api } = mountComposable(() => useEChart({ getOption: () => ({}) }))
    api.chartRef.value = document.createElement('div')
    await nextTick()
    api.initChart()

    const instance = getLastInstance()
    wrapper.unmount()

    expect(removeSpy).toHaveBeenCalledWith('resize', expect.any(Function))
    expect(instance.dispose).toHaveBeenCalled()
  })

  it('卸载时清理挂起的定时器，避免回调操作已销毁实例', async () => {
    const { wrapper, api } = mountComposable(() => useEChart({ getOption: () => ({}) }))
    api.chartRef.value = document.createElement('div')
    await nextTick()
    api.initChart()

    const instance = getLastInstance()
    instance.resize.mockClear()

    api.resizeChart()
    wrapper.unmount()
    await vi.advanceTimersByTimeAsync(500)

    expect(instance.resize).not.toHaveBeenCalled()
  })

  it('侧边栏折叠只触发一次重建', async () => {
    // 独立 reset，避免前面用例残留的 watch 干扰计数
    mocks.instances.length = 0
    vi.mocked(echarts.init).mockClear()

    const { api } = mountComposable(() => useEChart({ getOption: () => ({}) }))
    api.chartRef.value = document.createElement('div')
    await nextTick()
    api.initChart()

    const before = vi.mocked(echarts.init).mock.calls.length

    globalProxy!.isCollapse = true
    await nextTick()
    await vi.advanceTimersByTimeAsync(400)

    // 折叠只应额外初始化一次（DoughnutChart 曾重复注册两次 watch 导致两次重建）
    expect(vi.mocked(echarts.init).mock.calls.length - before).toBe(1)
  })

  it('watchSidebarCollapse: false 时折叠不重建', async () => {
    const { api } = mountComposable(() =>
      useEChart({ getOption: () => ({}), watchSidebarCollapse: false }),
    )
    api.chartRef.value = document.createElement('div')
    await nextTick()
    api.initChart()

    const initCalls = vi.mocked(echarts.init).mock.calls.length
    mocks.global.isCollapse = true
    await nextTick()
    await vi.advanceTimersByTimeAsync(400)

    expect(vi.mocked(echarts.init).mock.calls.length).toBe(initCalls)
  })

  it('onAfterInit 在普通与全屏初始化后都被调用', async () => {
    const onAfterInit = vi.fn()
    const { api } = mountComposable(() => useEChart({ getOption: () => ({}), onAfterInit }))
    api.chartRef.value = document.createElement('div')
    api.fullScreenChartRef.value = document.createElement('div')
    api.fullScreenDialogRef.value = { dialogVisible: false }
    await nextTick()

    api.initChart()
    expect(onAfterInit).toHaveBeenLastCalledWith(expect.anything(), { isFullScreen: false })

    api.handleFullScreen()
    await vi.advanceTimersByTimeAsync(150)
    expect(onAfterInit).toHaveBeenLastCalledWith(expect.anything(), { isFullScreen: true })
    expect(onAfterInit).toHaveBeenCalledTimes(2)
  })

  it('chartRef 为空时初始化安全跳过', async () => {
    const { api } = mountComposable(() => useEChart({ getOption: () => ({}) }))
    // chartRef 保持 null
    expect(() => api.initChart()).not.toThrow()
    expect(echarts.init).not.toHaveBeenCalled()
  })
})
