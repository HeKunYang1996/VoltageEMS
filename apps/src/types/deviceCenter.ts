import type { PointMeasurementAttr, PointTypeMeta } from '@/types/deviceConfiguration'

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

export interface DeviceMeasurement extends PointTypeMeta {
  measurement_id: number
  name: string
  unit?: string | null
  attr?: PointMeasurementAttr | null
}

export interface DeviceProduct {
  product_name: string
  displayName?: string | null
  type?: string | null
  measurements: DeviceMeasurement[]
}

export interface DeviceSnapshot {
  values: Record<string, unknown>
  timestamps: Record<string, unknown>
}

export type DeviceKind =
  | 'pv'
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
  /** Set when a numeric state code was translated into a label (e.g. Running / Stopped). */
  tone?: 'success' | 'warning' | 'info'
  /** Product `attr.displayGroup`; monitoring tiles with the same group are shown together. */
  group?: string
}

export type DeviceConnectionStatus = 'connected' | 'partial' | 'disconnected'

export interface DeviceOverview extends DeviceInstance {
  kind: DeviceKind
  typeLabel: string
  /** Product catalog `type` (`Inverter`, `ESS`, `Generator`, `Meter`, `Load`), the topology library grouping. */
  productType?: string | null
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

export interface DeviceProperty {
  property_id: number
  name: string
  unit?: string | null
  value?: unknown
}
