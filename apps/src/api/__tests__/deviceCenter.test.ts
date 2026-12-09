import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getOverviewInstances,
  getOverviewTopology,
  getOverviewChannelIds,
  getOverviewChannelState,
  getDeviceProperties,
  getDeviceAlarms,
  getProducts,
  getDeviceActions,
  executeInstanceAction,
} from '../deviceCenter'
import { Request } from '@/utils/request'

vi.mock('@/utils/request', () => ({ Request: { get: vi.fn(), post: vi.fn() } }))
beforeEach(() => vi.clearAllMocks())

describe('saved topology device scope', () => {
  it('loads the saved canvas instead of the instance parent tree', async () => {
    const flow = { nodes: [{ id: 'inverter', data: { instanceId: 2 } }], edges: [] }
    vi.mocked(Request.get).mockResolvedValue({ success: true, data: { flow_json: flow } } as never)
    await expect(getOverviewTopology()).resolves.toEqual(flow)
    expect(Request.get).toHaveBeenCalledWith(
      '/modApi/api/station/topology',
      undefined,
      expect.any(Object),
    )
  })

  it('requests only bound IDs, deduplicates them and discards out-of-scope response records', async () => {
    vi.mocked(Request.get).mockResolvedValue({
      success: true,
      data: {
        list: [
          { instance_id: 2, instance_name: 'Inverter', product_name: 'Hybrid_Inverter' },
          { instance_id: 99, instance_name: 'Unused PV', product_name: 'PV_Group' },
        ],
      },
    } as never)
    const result = await getOverviewInstances([2, 2])
    expect(result.map((i) => i.instance_id)).toEqual([2])
    expect(Request.get).toHaveBeenCalledWith(
      '/modApi/api/instances/search',
      { ids: '2' },
      expect.any(Object),
    )
  })

  it('does not query all instances for an empty topology', async () => {
    await expect(getOverviewInstances([])).resolves.toEqual([])
    expect(Request.get).not.toHaveBeenCalled()
  })

  it('fails a missing or malformed topology instead of treating it as an empty inventory filter', async () => {
    vi.mocked(Request.get).mockResolvedValue({ success: true, data: { tree: [] } } as never)
    await expect(getOverviewTopology()).rejects.toThrow('Saved station topology is unavailable')
  })
})

describe('device acquisition channel status', () => {
  it('deduplicates enabled measurement channels and ignores disabled or unbound routes', async () => {
    vi.mocked(Request.get).mockResolvedValue({
      success: true,
      data: {
        measurements: [
          { routing: { enabled: true, channel_id: 7 } },
          { routing: { enabled: true, channel_id: 7 } },
          { routing: { enabled: false, channel_id: 8 } },
          { routing: { enabled: true, channel_id: null } },
          {},
        ],
      },
    } as never)
    await expect(getOverviewChannelIds(2)).resolves.toEqual([7])
    expect(Request.get).toHaveBeenCalledWith(
      '/modApi/api/instances/2/points',
      undefined,
      expect.any(Object),
    )
  })
  it('uses connected rather than running and preserves false and unknown', async () => {
    for (const [data, expected] of [
      [{ connected: true, running: false }, true],
      [{ connected: false, running: true }, false],
      [{ running: true }, null],
    ]) {
      vi.mocked(Request.get).mockResolvedValue({ success: true, data } as never)
      await expect(getOverviewChannelState(7)).resolves.toBe(expected)
    }
    vi.mocked(Request.get).mockResolvedValue({ success: false } as never)
    await expect(getOverviewChannelState(7)).resolves.toBeNull()
  })
})

describe('instance rated properties', () => {
  it('reads instance property values including zero without substituting template defaults', async () => {
    const properties = [
      { property_id: 1, name: 'Offset', value: 0, unit: 'V' },
      { property_id: 2, name: 'Rated Power', unit: 'kW' },
    ]
    vi.mocked(Request.get).mockResolvedValue({ success: true, data: { properties } } as never)
    await expect(getDeviceProperties(2)).resolves.toEqual(properties)
    expect(Request.get).toHaveBeenCalledWith(
      '/modApi/api/instances/2/points',
      undefined,
      expect.any(Object),
    )
  })
})

describe('instance alarm scope', () => {
  it('queries by instance source and ID, never by display name', async () => {
    const data = { list: [{ id: 1, service_type: 'inst', channel_id: 2 }], total: 1 }
    vi.mocked(Request.get).mockResolvedValue({ success: true, data } as never)
    await expect(getDeviceAlarms(2, 3)).resolves.toEqual(data)
    expect(Request.get).toHaveBeenCalledWith(
      '/alarmApi/alerts',
      { service_type: 'inst', channel_id: 2, page: 3, page_size: 20 },
      expect.any(Object),
    )
  })
  it('rejects out-of-scope records instead of exposing another device alarms', async () => {
    for (const row of [
      { service_type: 'comsrv', channel_id: 2 },
      { service_type: 'inst', channel_id: 3 },
    ]) {
      vi.mocked(Request.get).mockResolvedValue({
        success: true,
        data: { list: [row], total: 1 },
      } as never)
      await expect(getDeviceAlarms(2, 1)).rejects.toThrow('Device alarms unavailable')
    }
  })
})

describe('product catalog and actions', () => {
  it('loads products with displayName and type', async () => {
    const products = [{ product_name: 'Three_Phase_PCS', displayName: 'PCS (Three Phase)', type: 'PCS' }]
    vi.mocked(Request.get).mockResolvedValue({ success: true, data: { count: 1, products } } as never)
    await expect(getProducts()).resolves.toEqual(products)
    expect(Request.get).toHaveBeenCalledWith('/modApi/api/products', undefined, expect.any(Object))
  })

  it('loads instance actions with enum metadata', async () => {
    const actions = [{ action_id: 1, name: 'Start Stop', unit: null, type: 'enum', enumData: [] }]
    vi.mocked(Request.get).mockResolvedValue({
      success: true,
      data: { measurements: [], actions, properties: [] },
    } as never)
    await expect(getDeviceActions(200)).resolves.toEqual(actions)
  })

  it('posts enum_key or value and returns the device value actually sent', async () => {
    const data = { message: 'Action executed', instance_id: 200, point_id: '1', value: 22 }
    vi.mocked(Request.post).mockResolvedValue({ success: true, data } as never)
    await expect(executeInstanceAction(200, { point_id: '1', enum_key: '1' })).resolves.toEqual(data)
    await executeInstanceAction(200, { point_id: '1', value: 22 })
    expect(Request.post).toHaveBeenNthCalledWith(
      1,
      '/modApi/api/instances/200/action',
      { point_id: '1', enum_key: '1' },
      expect.any(Object),
    )
    expect(Request.post).toHaveBeenNthCalledWith(
      2,
      '/modApi/api/instances/200/action',
      { point_id: '1', value: 22 },
      expect.any(Object),
    )
  })
})
