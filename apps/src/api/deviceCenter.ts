import { Request } from '@/utils/request'
import type { DeviceInstance, DeviceProduct, DeviceTopologyFlow } from '@/types/deviceCenter'

const readConfig = { skipGlobalLoading: true, showErrorMessage: false }

/** Fetch metadata only for instances explicitly bound in the saved station topology. */
export async function getOverviewInstances(ids: number[]): Promise<DeviceInstance[]> {
  const requested = [...new Set(ids)]
  const scope = new Set(requested)
  const instances = new Map<number, DeviceInstance>()
  for (let offset = 0; offset < requested.length; offset += 100) {
    const response = await Request.get<{ list: DeviceInstance[] }>(
      '/modApi/api/instances/search',
      { ids: requested.slice(offset, offset + 100).join(',') },
      readConfig,
    )
    if (!response.success || !Array.isArray(response.data?.list)) {
      throw new Error('Unable to load topology devices.')
    }
    response.data.list.forEach((item) => {
      if (scope.has(item.instance_id)) instances.set(item.instance_id, item)
    })
  }
  return [...instances.values()]
}

export async function getOverviewTopology(): Promise<DeviceTopologyFlow> {
  const response = await Request.get<{ flow_json: DeviceTopologyFlow }>(
    '/modApi/api/station/topology',
    undefined,
    readConfig,
  )
  const flow = response.data?.flow_json
  if (!response.success || !Array.isArray(flow?.nodes) || !Array.isArray(flow?.edges)) {
    throw new Error('Saved station topology is unavailable.')
  }
  return flow
}

export async function getOverviewProduct(name: string): Promise<DeviceProduct> {
  const response = await Request.get<{ product: DeviceProduct }>(
    `/modApi/api/products/${encodeURIComponent(name)}/points`,
    undefined,
    readConfig,
  )
  if (!response.success || !response.data?.product) {
    throw new Error('Device point definitions are unavailable.')
  }
  return response.data.product
}
