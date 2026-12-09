import { Request } from '@/utils/request'
import type { DeviceInstance, DeviceProduct, DeviceTopologyFlow } from '@/types/deviceCenter'
import type {
  ExecuteActionRequest,
  ExecuteActionResponse,
  InstanceActionItem,
  InstancePointList,
  ProductListItem,
  ProductListResponse,
} from '@/types/deviceConfiguration'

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

/** Product catalog: `product_name` is the key, `displayName` the label, `type` the category. */
export async function getProducts(): Promise<ProductListItem[]> {
  const response = await Request.get<ProductListResponse>('/modApi/api/products', undefined, readConfig)
  if (!response.success || !Array.isArray(response.data?.products))
    throw new Error('Product catalog unavailable.')
  return response.data.products
}

/** Controllable actions of an instance, including the instance-effective enum values. */
export async function getDeviceActions(instanceId: number): Promise<InstanceActionItem[]> {
  const response = await Request.get<InstancePointList>(
    `/modApi/api/instances/${instanceId}/points`,
    undefined,
    readConfig,
  )
  if (!response.success || !Array.isArray(response.data?.actions))
    throw new Error('Device actions unavailable')
  return response.data.actions
}

/**
 * Execute an action. Enum actions send `enum_key` and the backend resolves the device value;
 * numeric actions send `value`. Errors (422 config / 503 offline) are shown by the request layer.
 */
export async function executeInstanceAction(
  instanceId: number,
  body: ExecuteActionRequest,
): Promise<ExecuteActionResponse> {
  const response = await Request.post<ExecuteActionResponse>(
    `/modApi/api/instances/${instanceId}/action`,
    body,
    { skipGlobalLoading: true },
  )
  if (!response.success) throw new Error(response.message || 'Action failed')
  return response.data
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

/** Only enabled measurement routes participate in device communication status. */
export async function getOverviewChannelIds(instanceId: number): Promise<number[]> {
  const response = await Request.get<import('@/types/deviceConfiguration').InstancePointList>(
    `/modApi/api/instances/${instanceId}/points`,
    undefined,
    readConfig,
  )
  if (!response.success || !Array.isArray(response.data?.measurements))
    throw new Error('Unable to load acquisition channels.')
  return [
    ...new Set(
      response.data.measurements.flatMap((point) => {
        const route = point.routing
        return route?.enabled === true &&
          typeof route.channel_id === 'number' &&
          route.channel_id > 0
          ? [route.channel_id]
          : []
      }),
    ),
  ]
}

export async function getOverviewChannelState(channelId: number): Promise<boolean | null> {
  const response = await Request.get<{ connected: boolean }>(
    `/comApi/api/channels/${channelId}/status`,
    undefined,
    readConfig,
  )
  return response.success && typeof response.data?.connected === 'boolean'
    ? response.data.connected
    : null
}

export async function getDeviceProperties(
  instanceId: number,
): Promise<import('@/types/deviceCenter').DeviceProperty[]> {
  const response = await Request.get<{
    properties: import('@/types/deviceCenter').DeviceProperty[]
  }>(`/modApi/api/instances/${instanceId}/points`, undefined, readConfig)
  if (!response.success || !Array.isArray(response.data?.properties))
    throw new Error('Device information unavailable')
  return response.data.properties
}

export interface DeviceAlarm {
  id: number
  service_type: string
  channel_id: number
  rule_name: string
  point_name: string | null
  warning_level: number
  current_value: number
  unit: string | null
  triggered_at: number
  status: string
  device_name?: string | null
  operator?: string | null
  threshold_value?: number | string | null
}
export async function getDeviceAlarms(instanceId: number, page: number, warningLevel?: number) {
  const response = await Request.get<{ list: DeviceAlarm[]; total: number }>(
    '/alarmApi/alerts',
    {
      service_type: 'inst',
      channel_id: instanceId,
      page,
      page_size: 20,
      ...(warningLevel ? { warning_level: warningLevel } : {}),
    },
    readConfig,
  )
  if (
    !response.success ||
    !Array.isArray(response.data?.list) ||
    response.data.list.some(
      (item) => item.service_type !== 'inst' || item.channel_id !== instanceId,
    )
  )
    throw new Error('Device alarms unavailable')
  return response.data
}
