import { defineComponent, h } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useForecastData } from '../useForecastData'

const mocks = vi.hoisted(() => ({
  summary: vi.fn(),
  accuracy: vi.fn(),
  pv: vi.fn(),
  load: vi.fn(),
}))
vi.mock('@/api/forecast', () => ({
  fetchForecastSummary: mocks.summary,
  fetchForecastAccuracy: mocks.accuracy,
  fetchForecastPV: mocks.pv,
  fetchForecastLoad: mocks.load,
}))

const HOUR = 3_600_000
const START = Date.parse('2026-12-10T00:00:00Z')
const series = (predicted: number, actual: number | null) => ({
  target_type: 'pv' as const,
  message: null,
  data: Array.from({ length: 3 }, (_, index) => ({
    ts: new Date(START + index * HOUR).toISOString(),
    predicted,
    actual,
    p10: null,
    p50: null,
    p90: null,
    weather: null,
  })),
})

const wrappers: ReturnType<typeof mount>[] = []
function setup() {
  let result!: ReturnType<typeof useForecastData>
  wrappers.push(
    mount(
      defineComponent({
        setup() {
          result = useForecastData()
          return () => h('div')
        },
      }),
    ),
  )
  return result
}

beforeEach(() => {
  vi.clearAllMocks()
  mocks.summary.mockResolvedValue({
    total_pv_generation: 120.5,
    total_load: 200,
    self_consumption_ratio: 60,
    net_power: -12,
    last_updated: '2026-12-10T00:00:00Z',
    pv_generation_vs_yesterday_pct: 4,
    load_vs_yesterday_pct: null,
    self_consumption_vs_yesterday_pct: null,
    net_power_vs_yesterday_pct: null,
    battery_soc: null,
    weather: null,
  })
  mocks.accuracy.mockResolvedValue({
    pv: { mae: 1, mape: 2, rmse: 3, sample_count: 24 },
    load: { mae: 1, mape: 2, rmse: 3, sample_count: 24 },
    period_days: 7,
  })
  mocks.pv.mockResolvedValue(series(5, 4))
  mocks.load.mockResolvedValue(series(8, null))
})
afterEach(() => {
  wrappers.splice(0).forEach((wrapper) => wrapper.unmount())
})

describe('forecast dashboard data', () => {
  it('maps the API responses without inventing values', async () => {
    const data = setup()
    await flushPromises()
    expect(data.summary.value?.total_pv_generation).toBe(120.5)
    expect(data.accuracy.value?.pv.mae).toBe(1)
    expect(data.pv.value.points).toHaveLength(3)
    expect(data.window.value).toMatchObject({ intervalMinutes: 60 })
    expect(data.chartPoints.value.pv[0]).toEqual({
      ts: new Date(START).toISOString(),
      predictedKw: 5,
      actualKw: 4,
    })
    expect(data.chartPoints.value.load[0]?.actualKw).toBeNull()
    expect(data.error.value).toBe('')
  })

  it('surfaces a total failure instead of substituting local data', async () => {
    mocks.summary.mockRejectedValue(new Error('offline'))
    mocks.accuracy.mockRejectedValue(new Error('offline'))
    mocks.pv.mockRejectedValue(new Error('offline'))
    mocks.load.mockRejectedValue(new Error('offline'))
    const data = setup()
    await flushPromises()
    expect(data.summary.value).toBeNull()
    expect(data.pv.value.points).toEqual([])
    expect(data.error.value).toBe('Forecast service is unavailable.')
  })

  it('keeps partial results and reports that something is missing', async () => {
    mocks.pv.mockRejectedValue(new Error('offline'))
    const data = setup()
    await flushPromises()
    expect(data.summary.value).not.toBeNull()
    expect(data.load.value.points).toHaveLength(3)
    expect(data.error.value).toBe('Some forecast data is unavailable.')
  })

  it('passes the per-target API message through for an empty series', async () => {
    mocks.load.mockResolvedValue({ target_type: 'load', message: 'model not trained', data: [] })
    const data = setup()
    await flushPromises()
    expect(data.load.value.points).toEqual([])
    expect(data.load.value.message).toBe('model not trained')
  })
})
