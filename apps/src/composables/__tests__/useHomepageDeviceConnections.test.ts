import { defineComponent, h } from 'vue'
import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useHomepageDeviceConnections } from '../useHomepageDeviceConnections'
import { useDeviceCenter } from '../useDeviceCenter'
import wsManager from '@/utils/websocket'
const mocks = vi.hoisted(() => ({
  topology: vi.fn(),
  inventory: vi.fn(),
  product: vi.fn(),
  points: vi.fn(),
  subscriptions: [] as any[],
}))
vi.mock('@/api/deviceCenter', () => ({
  getOverviewTopology: mocks.topology,
  getOverviewInstances: mocks.inventory,
  getOverviewProduct: mocks.product,
}))
vi.mock('@/api/devicesManagement', () => ({ getInstancePoints: mocks.points }))
vi.mock('vue-router', () => ({ useRoute: () => ({ query: { data: 'live' } }) }))
vi.mock('@/composables/useHomepageDemo', () => ({ isHomepageDemoMode: () => false }))
vi.mock('@/utils/sampleData', () => ({ isSampleDataEnabled: () => false }))
vi.mock('@/utils/websocket', async () => ({
  default: { isConnected: (await import('vue')).ref(true) },
}))
vi.mock('@/composables/useTopologySubscribe', () => ({
  default: (ids: any, config: any, listeners: any) =>
    mocks.subscriptions.push({ ids, config, listeners }),
}))
const wrappers: ReturnType<typeof mount>[] = []
const NOW = Date.parse('2026-12-09T08:00:00Z')
function setup<T>(use: () => T): T {
  let result!: T
  wrappers.push(
    mount(
      defineComponent({
        setup() {
          result = use()
          return () => h('div')
        },
      }),
    ),
  )
  return result
}
const routing = { enabled: true, channel_id: 10, channel_point_id: 1, channel_type: 'T' }
function definitions() {
  return {
    measurements: [1, 2].map((measurement_id) => ({
      measurement_id,
      name: `M${measurement_id}`,
      unit: '',
      routing: { ...routing },
    })),
    actions: [{ action_id: 1, name: 'A1', unit: '', routing: { ...routing, channel_type: 'A' } }],
    properties: [],
  }
}
function emit(
  id: number,
  type = 'M',
  values: Record<string, any> = { '1': 0, '2': 10 },
  timestamps = Object.fromEntries(Object.keys(values).map((key) => [key, Date.now()])),
  source = 'inst',
) {
  for (const sub of mocks.subscriptions)
    sub.listeners.onBatchDataUpdate({
      updates: [{ source, channel_id: id, data_type: type, values, ts: timestamps }],
    })
}
function complete(id: number) {
  emit(id)
  emit(id, 'A', { '1': 0 })
}
beforeEach(() => {
  vi.useFakeTimers()
  vi.setSystemTime(NOW)
  vi.clearAllMocks()
  mocks.subscriptions.length = 0
  wsManager.isConnected.value = true
  mocks.topology.mockResolvedValue({
    nodes: [1, 2, 3, 4, 5].map((id) => ({ id: String(id), data: { instanceId: id } })),
    edges: [],
  })
  mocks.inventory.mockResolvedValue([
    { instance_id: 1, instance_name: 'Inverter A', product_name: 'AC_Inverter' },
    { instance_id: 2, instance_name: 'Inverter B', product_name: 'AC_Inverter' },
    { instance_id: 3, instance_name: 'Battery A', product_name: 'Battery' },
    { instance_id: 4, instance_name: 'Generator group', product_name: 'Generator' },
    { instance_id: 5, instance_name: 'Diesel A', product_name: 'Diesel' },
  ])
  mocks.product.mockImplementation(async (name) => ({
    product_name: name,
    measurements: [{ measurement_id: 1, name: 'Power' }],
  }))
  mocks.points.mockImplementation(async () => ({ success: true, data: definitions() }))
})
afterEach(() => {
  wrappers.splice(0).forEach((w) => w.unmount())
  vi.useRealTimers()
})
describe('shared homepage and Device EMS data connection', () => {
  it('subscribes to M and A, excludes grouping nodes, and counts zero and all defined points', async () => {
    const home = setup(useHomepageDeviceConnections)
    await flushPromises()
    expect(home.devices.value.map((d) => d.instance_id)).toEqual([1, 2, 3, 5])
    expect(mocks.subscriptions[0].config.dataTypes).toEqual(['M', 'A'])
    expect(home.devices.value.every((d) => d.connectionState.status === 'disconnected')).toBe(true)
    complete(1)
    emit(2)
    emit(3, 'A', { '1': 0 })
    await flushPromises()
    expect(home.devices.value.map((d) => d.connectionState.status)).toEqual([
      'connected',
      'partial',
      'partial',
      'disconnected',
    ])
  })
  it('reports partial when an A route is unbound and disconnected when all routes are disabled', async () => {
    mocks.points.mockImplementation(async (id) => {
      const data = definitions()
      if (id === 1) delete (data.actions[0] as any).routing
      if (id === 2)
        for (const p of [...data.measurements, ...data.actions]) p.routing.enabled = false
      return { success: true, data }
    })
    const home = setup(useHomepageDeviceConnections)
    await flushPromises()
    complete(1)
    complete(2)
    expect(home.devices.value[0].connectionState.status).toBe('partial')
    expect(home.devices.value[1].connectionState.status).toBe('disconnected')
  })
  it('preserves omitted fields until their source timestamp expires; receipt time does not refresh them', async () => {
    const center = setup(useDeviceCenter)
    await flushPromises()
    complete(1)
    await vi.advanceTimersByTimeAsync(55_000)
    emit(1, 'M', { '1': 1 })
    emit(1, 'A', { '1': 2 })
    expect(center.overview.value.devices[0].connectionState.status).toBe('connected')
    await vi.advanceTimersByTimeAsync(10_000)
    expect(center.overview.value.devices[0].connectionState.status).toBe('partial')
    await vi.advanceTimersByTimeAsync(60_000)
    expect(center.overview.value.devices[0].connectionState.status).toBe('disconnected')
  })
  it('keeps overlapping M/A IDs separate and rejects wrong instance/source and missing source timestamps', async () => {
    const center = setup(useDeviceCenter)
    await flushPromises()
    complete(1)
    emit(1, 'A', { '1': null })
    expect(center.overview.value.devices[0].connectionState.status).toBe('partial')
    emit(1, 'A', { '1': 0 }, {}, 'inst')
    expect(center.overview.value.devices[0].connectionState.status).toBe('partial')
    emit(1, 'A', { '1': 0 }, { '1': NOW }, 'comsrv')
    complete(999)
    expect(center.overview.value.devices[0].connectionState.status).toBe('partial')
    expect(center.snapshots.value[1].values).toEqual({ '1': 0, '2': 10 })
  })
  it('clears connection certainty on socket loss and requires new M/A samples after reconnect', async () => {
    const home = setup(useHomepageDeviceConnections)
    await flushPromises()
    complete(1)
    wsManager.isConnected.value = false
    await flushPromises()
    expect(home.devices.value[0].connectionState.status).toBe('disconnected')
    wsManager.isConnected.value = true
    await flushPromises()
    expect(home.devices.value[0].connectionState.status).toBe('disconnected')
    emit(1)
    expect(home.devices.value[0].connectionState.status).toBe('partial')
    emit(1, 'A', { '1': 0 })
    expect(home.devices.value[0].connectionState.status).toBe('connected')
  })
  it('refreshes changed bindings/inventory and does not call APIs after disposal', async () => {
    const home = setup(useHomepageDeviceConnections)
    await flushPromises()
    complete(1)
    mocks.topology.mockResolvedValue({ nodes: [{ id: '1', data: { instanceId: 1 } }], edges: [] })
    mocks.points.mockImplementation(async () => {
      const data = definitions()
      data.actions[0].routing.enabled = false
      return { success: true, data }
    })
    await vi.advanceTimersByTimeAsync(10_000)
    await flushPromises()
    expect(home.devices.value.map((d) => d.instance_id)).toEqual([1])
    expect(home.devices.value[0].connectionState.status).toBe('partial')
    wrappers.splice(0).forEach((w) => w.unmount())
    const count = mocks.points.mock.calls.length
    await vi.advanceTimersByTimeAsync(20_000)
    expect(mocks.points).toHaveBeenCalledTimes(count)
  })
  it('makes failed point metadata unavailable while preserving missing topology devices', async () => {
    mocks.inventory.mockResolvedValue([])
    mocks.points.mockRejectedValue(new Error('metadata unavailable'))
    const home = setup(useHomepageDeviceConnections)
    await flushPromises()
    expect(home.devices.value).toHaveLength(5)
    expect(home.devices.value.every((d) => d.connectionState.status === 'disconnected')).toBe(true)
  })
  it('uses the same state results on homepage and Device for identical live updates', async () => {
    const home = setup(useHomepageDeviceConnections)
    const device = setup(useDeviceCenter)
    await flushPromises()
    complete(1)
    emit(2)
    await flushPromises()
    expect(home.devices.value.map((d) => d.connectionState)).toEqual(
      device.overview.value.devices.map((d) => d.connectionState),
    )
  })
})
