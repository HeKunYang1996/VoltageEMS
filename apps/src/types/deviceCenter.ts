export interface DeviceInstance {
  instance_id: number
  instance_name: string
  product_name: string
  parent_id?: number | null
}

export interface DeviceTopologyFlow {
  nodes: Array<{
    id: string
    data: { instanceId?: number | null; productName?: string; label?: string }
  }>
  edges: Array<{ source: string; target: string }>
}

export interface DeviceMeasurement {
  measurement_id: number
  name: string
  unit?: string | null
}

export interface DeviceProduct {
  product_name: string
  measurements: DeviceMeasurement[]
}

export interface DeviceSnapshot {
  values: Record<string, unknown>
  timestamps: Record<string, unknown>
}

export type DeviceKind =
  | 'hybrid'
  | 'inverter'
  | 'battery'
  | 'pcs'
  | 'diesel'
  | 'meter'
  | 'load'
  | 'other'
export type DataQuality = 'fresh' | 'stale' | 'partial' | 'unverified' | 'missing' | 'disconnected'

export interface DeviceMetric {
  id: number
  name: string
  unit: string
  value: string
  timestamp: number | null
  available: boolean
  quality: DataQuality
}

export type DeviceConnectionStatus = 'online' | 'offline' | 'disconnected'

export interface DeviceOverview extends DeviceInstance {
  kind: DeviceKind
  typeLabel: string
  metrics: DeviceMetric[]
  /** Aggregate data freshness for detail views; not shown as its own table column. */
  quality: DataQuality
  updatedAt: number | null
  connectionState: {
    status: DeviceConnectionStatus
    text: string
    tone: 'success' | 'warning' | 'danger' | 'info'
  }
  attachments: Array<DeviceInstance & { metrics: DeviceMetric[] }>
  relatedIds: number[]
}

export interface DeviceRelation {
  source: number
  target: number
}
