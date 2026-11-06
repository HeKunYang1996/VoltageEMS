import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getOverviewInstances, getOverviewTopology } from '../deviceCenter'
import { Request } from '@/utils/request'

vi.mock('@/utils/request', () => ({ Request: { get: vi.fn() } }))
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
