import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import MetricHistoryChart from '../MetricHistoryChart.vue'
import { batchQueryHistory } from '@/api/Statistic/overview'
import type { DeviceMetric } from '@/types/deviceCenter'
vi.mock('element-plus/es/components/base/style/css', () => ({}))
vi.mock('element-plus/es/components/button/style/css', () => ({}))
vi.mock('@/api/Statistic/overview', () => ({ batchQueryHistory: vi.fn() }))
vi.mock('@/components/charts/lineChart.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'HistoryPlotStub',
      props: ['xAxiosOption', 'yAxiosOption', 'series', 'gridConfig'],
      setup: () => () => h('div'),
    }),
  }
})
const metric: DeviceMetric = {
  id: 1,
  name: 'AC Power',
  unit: 'kW',
  value: '10',
  available: true,
  timestamp: Date.now(),
  quality: 'fresh',
}
beforeEach(() => vi.clearAllMocks())
describe('embedded metric history', () => {
  it('keeps chart inputs stable during live telemetry updates so zoom is not reset', async () => {
    const wrapper = mount(MetricHistoryChart, {
      props: { instanceId: 2, metric, hours: 24, mock: true },
    })
    const chart = wrapper.findComponent({ name: 'HistoryPlotStub' })
    const initial = chart.props()
    await wrapper.setProps({ metric: { ...metric, value: '12', timestamp: Date.now() + 1000 } })
    expect(chart.props('xAxiosOption')).toBe(initial.xAxiosOption)
    expect(chart.props('series')).toBe(initial.series)
    expect(chart.props('gridConfig')).toBe(initial.gridConfig)
    expect(batchQueryHistory).not.toHaveBeenCalled()
    wrapper.unmount()
  })
  it('aborts a pending real history request when its tile is closed', () => {
    vi.mocked(batchQueryHistory).mockImplementation(() => new Promise(() => {}))
    const wrapper = mount(MetricHistoryChart, {
      props: { instanceId: 2, metric, hours: 24, mock: false },
    })
    const signal = vi.mocked(batchQueryHistory).mock.calls[0]?.[1]
    expect(signal?.aborted).toBe(false)
    wrapper.unmount()
    expect(signal?.aborted).toBe(true)
  })
  it('queries the exact custom boundaries and derives aggregation from their duration', async () => {
    vi.mocked(batchQueryHistory).mockResolvedValue({ success: true, data: { series: [] } } as never)
    const start = Date.parse('2026-11-02T03:15:00Z')
    const end = Date.parse('2026-11-04T07:45:00Z')
    const wrapper = mount(MetricHistoryChart, {
      props: { instanceId: 6, metric, hours: 24, range: [start, end], mock: false },
    })
    await flushPromises()
    expect(batchQueryHistory).toHaveBeenCalledWith(
      {
        start_time: new Date(start).toISOString(),
        end_time: new Date(end).toISOString(),
        interval_seconds: Math.ceil((end - start) / 120000),
        series: [{ redis_key: 'inst:6:M', point_id: '1' }],
      },
      expect.any(AbortSignal),
    )
    wrapper.unmount()
  })

  it('cancels earlier requests when custom dates change, waits on clear, and resumes a preset', async () => {
    vi.mocked(batchQueryHistory).mockImplementation(() => new Promise(() => {}))
    const start = Date.parse('2026-11-02T00:00:00Z')
    const wrapper = mount(MetricHistoryChart, {
      props: { instanceId: 6, metric, hours: 24, range: [start, start + 3600000], mock: false },
    })
    const firstSignal = vi.mocked(batchQueryHistory).mock.calls[0]![1]!
    // Same duration, different dates must still initiate a new query.
    await wrapper.setProps({ range: [start + 3600000, start + 7200000] })
    expect(firstSignal.aborted).toBe(true)
    expect(batchQueryHistory).toHaveBeenCalledTimes(2)
    const secondSignal = vi.mocked(batchQueryHistory).mock.calls[1]![1]!
    await wrapper.setProps({ range: null })
    expect(secondSignal.aborted).toBe(true)
    expect(batchQueryHistory).toHaveBeenCalledTimes(2)
    expect(wrapper.text()).toContain('Select a start and end time')
    await wrapper.setProps({ range: undefined, hours: 6 })
    expect(batchQueryHistory).toHaveBeenCalledTimes(3)
    const request = vi.mocked(batchQueryHistory).mock.calls[2]![0]
    expect(Date.parse(request.end_time) - Date.parse(request.start_time)).toBe(6 * 3600000)
    wrapper.unmount()
  })

  it('keeps mock samples within the selected custom period', () => {
    const start = Date.parse('2026-11-02T00:00:00Z')
    const end = start + 48 * 3600000
    const wrapper = mount(MetricHistoryChart, {
      props: { instanceId: 6, metric, hours: 24, range: [start, end], mock: true },
    })
    const labels = wrapper
      .findComponent({ name: 'HistoryPlotStub' })
      .props('xAxiosOption').xAxiosData
    expect(labels[0]).toBe(
      new Date(start).toLocaleString([], {
        month: '2-digit',
        day: '2-digit',
        hour: '2-digit',
        minute: '2-digit',
        hour12: false,
      }),
    )
    expect(labels.at(-1)).toBe(
      new Date(end).toLocaleString([], {
        month: '2-digit',
        day: '2-digit',
        hour: '2-digit',
        minute: '2-digit',
        hour12: false,
      }),
    )
    expect(batchQueryHistory).not.toHaveBeenCalled()
    wrapper.unmount()
  })
  it('does not query an empty or reversed custom interval', () => {
    const wrapper = mount(MetricHistoryChart, {
      props: { instanceId: 6, metric, hours: 24, range: [2000, 1000], mock: false },
    })
    expect(batchQueryHistory).not.toHaveBeenCalled()
    expect(wrapper.text()).toContain('Select a valid time range')
    wrapper.unmount()
  })
})

describe('grouped point history', () => {
  it('queries every member in one request and aligns curves with gaps on a shared timeline', async () => {
    const t1 = '2026-12-09T00:00:00Z',
      t2 = '2026-12-09T01:00:00Z'
    vi.mocked(batchQueryHistory).mockResolvedValue({
      success: true,
      data: {
        series: [
          {
            redis_key: 'inst:2:M',
            point_id: '1',
            data: [
              { timestamp: t1, value: 230 },
              { timestamp: t2, value: 231 },
            ],
          },
          { redis_key: 'inst:2:M', point_id: '2', data: [{ timestamp: t2, value: 232 }] },
          { redis_key: 'inst:2:M', point_id: '3', data: [{ timestamp: t1, value: 233 }] },
        ],
      },
    } as never)
    const phases = [1, 2, 3].map((id) => ({ ...metric, id, name: `L${id} Voltage`, unit: 'V' }))
    const wrapper = mount(MetricHistoryChart, {
      props: { instanceId: 2, metric: phases[0], phases, hours: 24, mock: false },
    })
    await flushPromises()
    expect(vi.mocked(batchQueryHistory).mock.calls[0][0].series).toEqual(
      phases.map((m) => ({ redis_key: 'inst:2:M', point_id: String(m.id) })),
    )
    const chart = wrapper.findComponent({ name: 'HistoryPlotStub' })
    expect(chart.props('series').map((s: any) => s.data)).toEqual([
      [230, 231],
      [null, 232],
      [233, null],
    ])
    const initial = chart.props('series')
    await wrapper.setProps({
      phases: phases.map((m) => ({ ...m, value: '240', timestamp: Date.now() })),
    })
    expect(chart.props('series')).toBe(initial)
    expect(batchQueryHistory).toHaveBeenCalledTimes(1)
    wrapper.unmount()
  })
  it('labels mixed units without assigning the first point unit to the whole group', async () => {
    const a = { ...metric, id: 1, name: 'Voltage', unit: 'V' },
      b = { ...metric, id: 2, name: 'Current', unit: 'A' }
    const wrapper = mount(MetricHistoryChart, {
      props: { instanceId: 2, metric: a, phases: [a, b], hours: 24, mock: true },
    })
    await flushPromises()
    const chart = wrapper.findComponent({ name: 'HistoryPlotStub' })
    expect(chart.props('yAxiosOption').yUnit).toBe('')
    expect(chart.props('series').map((s: any) => s.name)).toEqual(['Voltage (V)', 'Current (A)'])
    wrapper.unmount()
  })
})
