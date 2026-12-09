import type { DeviceConnectionStatus, DeviceKind } from '@/types/deviceCenter'

export interface HomeHealthDevice {
  instance_id: number
  instance_name: string
  product_name: string
  /** Product catalog `type`; the major category in the current (bundled) library. */
  productType?: string | null
  kind?: DeviceKind
  connectionState: { status: DeviceConnectionStatus; text: string }
}

/**
 * Major device categories (`大类`), titled exactly like the topology library panel.
 * Station and Environment never reach the topology, so the live rows top out at five.
 */
export const MAJOR_CATEGORIES = ['Inverter', 'ESS', 'Generator', 'Meter', 'Load'] as const
const EXTRA_CATEGORIES = ['Station', 'Environment'] as const
export const OTHER_CATEGORY = 'Other'

export type HomeDeviceCategory =
  | (typeof MAJOR_CATEGORIES)[number]
  | (typeof EXTRA_CATEGORIES)[number]
  | typeof OTHER_CATEGORY

/**
 * Roll fine-grained product types up to their major category.
 * The library used to expose `Inverter`/`ESS`/`Generator` as `type`; the newer one
 * splits those into `AC_Inverter`, `Hybrid_Inverter`, `Battery`, `PCS`, `Diesel`, `PV`.
 * Both versions resolve to the same five rows.
 */
const CATEGORY_BY_KIND: Partial<Record<DeviceKind, HomeDeviceCategory>> = {
  inverter: 'Inverter',
  hybrid: 'Inverter',
  pcs: 'ESS',
  battery: 'ESS',
  pv: 'Generator',
  diesel: 'Generator',
  meter: 'Meter',
  load: 'Load',
}

const KNOWN_CATEGORIES = new Set<string>([...MAJOR_CATEGORIES, ...EXTRA_CATEGORIES, OTHER_CATEGORY])
/** Row order: the five major categories first, then the never-topology ones. */
const CATEGORY_ORDER: readonly string[] = [...MAJOR_CATEGORIES, ...EXTRA_CATEGORIES, OTHER_CATEGORY]

/** Major category of a device: the catalog `type` when it is one, otherwise its product kind. */
export function homeDeviceCategory(device: HomeHealthDevice): HomeDeviceCategory {
  const type = device.productType?.trim()
  if (type && KNOWN_CATEGORIES.has(type)) return type as HomeDeviceCategory
  return (device.kind && CATEGORY_BY_KIND[device.kind]) || OTHER_CATEGORY
}

export interface HomeDeviceGroup<T extends HomeHealthDevice> {
  /** Major category, used as the row key. */
  id: HomeDeviceCategory
  label: string
  /** Icon of the group's first device, so a mixed group still shows a real product image. */
  glyphKind: DeviceKind
  glyphProduct: string
  devices: T[]
  /** Device kinds present in the group, for the Devices page `type` filter. */
  kinds: DeviceKind[]
  connected: number
  hasDisconnected: boolean
}

export type HomeDeviceSummary = Record<DeviceConnectionStatus, number> & { total: number }

const categoryRank = (category: string): number => {
  const index = CATEGORY_ORDER.indexOf(category)
  return index === -1 ? CATEGORY_ORDER.length : index
}

/** Groups devices by major category; only categories that actually have devices are returned. */
export function groupHomeDevices<T extends HomeHealthDevice>(devices: T[]) {
  const summary: HomeDeviceSummary = { connected: 0, disconnected: 0, partial: 0, total: 0 }
  const buckets = new Map<HomeDeviceCategory, T[]>()
  for (const device of devices) {
    summary[device.connectionState.status] += 1
    summary.total += 1
    const id = homeDeviceCategory(device)
    buckets.set(id, [...(buckets.get(id) ?? []), device])
  }
  const groups: HomeDeviceGroup<T>[] = [...buckets.entries()]
    .sort(([a], [b]) => categoryRank(a) - categoryRank(b) || a.localeCompare(b))
    .map(([id, members]) => {
      const first = members[0]!
      return {
        id,
        label: id,
        glyphKind: first.kind ?? 'other',
        glyphProduct: first.product_name,
        devices: members,
        kinds: [...new Set(members.map((d) => d.kind).filter((k): k is DeviceKind => !!k))],
        connected: members.filter((d) => d.connectionState.status === 'connected').length,
        hasDisconnected: members.some((d) => d.connectionState.status === 'disconnected'),
      }
    })
  return { summary, groups }
}

const STATUS_PRIORITY: Record<DeviceConnectionStatus, number> = {
  disconnected: 0,
  partial: 1,
  connected: 2,
}

/**
 * Dots that fit one row: faults first, the rest folded into `hidden`.
 * Keeps the original order within each status.
 */
export function visibleHomeDevices<T extends HomeHealthDevice>(devices: T[], limit: number) {
  if (devices.length <= limit) return { shown: devices, hidden: 0 }
  const sorted = [...devices].sort(
    (a, b) => STATUS_PRIORITY[a.connectionState.status] - STATUS_PRIORITY[b.connectionState.status],
  )
  const keep = Math.max(0, limit - 1)
  return { shown: sorted.slice(0, keep), hidden: devices.length - keep }
}

const SAMPLE_TEXT: Record<DeviceConnectionStatus, string> = {
  connected: 'Connected',
  disconnected: 'Disconnected',
  partial: 'Partially connected',
}

/** Deterministic illustrative states for demo/sample mode; never used for live data. */
export function sampleConnectionState(index: number): HomeHealthDevice['connectionState'] {
  const status: DeviceConnectionStatus =
    index % 7 === 3 ? 'disconnected' : index % 7 === 5 ? 'partial' : 'connected'
  return { status, text: SAMPLE_TEXT[status] }
}
