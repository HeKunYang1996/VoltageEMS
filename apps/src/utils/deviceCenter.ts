import type {
  DataQuality,
  DeviceInstance,
  DeviceKind,
  DeviceMeasurement,
  DeviceMetric,
  DeviceOverview,
  DeviceProduct,
  DeviceRelation,
  DeviceSnapshot,
  DeviceTopologyFlow,
} from '@/types/deviceCenter'

export const DATA_STALE_AFTER_MS = 60_000
export const normalizeProductName = (value: string) => value.toLowerCase().replace(/[^a-z0-9]/g, '')
export const isPvGroup = (name: string) =>
  ['pvgroup', 'pvdcdc'].includes(normalizeProductName(name))
const isGrouping = (name: string) =>
  ['station', 'environment', 'ess', 'generator'].includes(normalizeProductName(name))

export const DEVICE_TYPES: Record<DeviceKind, string> = {
  hybrid: 'Hybrid inverter',
  inverter: 'PV inverter',
  battery: 'Battery',
  pcs: 'PCS',
  diesel: 'Diesel generator',
  meter: 'Meter',
  load: 'Load',
  other: 'Other',
}
export const QUALITY_LABELS: Record<DataQuality, string> = {
  fresh: 'Fresh',
  stale: 'Stale',
  partial: 'Partial data',
  unverified: 'Time unknown',
  missing: 'No data',
  disconnected: 'Disconnected',
}

export const qualityLabel = (quality: DataQuality): string => QUALITY_LABELS[quality]

export function deviceKind(name: string): DeviceKind {
  const key = normalizeProductName(name)
  if (key === 'hybridinverter') return 'hybrid'
  if (['acinverter', 'pvinverter'].includes(key)) return 'inverter'
  if (['battery', 'batterybank', 'bms'].includes(key)) return 'battery'
  if (key === 'pcs') return 'pcs'
  if (['diesel', 'dieselgenerator'].includes(key)) return 'diesel'
  if (key.includes('meter')) return 'meter'
  if (key.includes('load')) return 'load'
  return 'other'
}

/** Accept source timestamps in seconds, milliseconds, microseconds or ISO form. Never use receipt time. */
export function measurementTime(value: unknown): number | null {
  if (value === null || value === undefined || value === '') return null
  const numeric = typeof value === 'number' || typeof value === 'string' ? Number(value) : NaN
  if (Number.isFinite(numeric) && numeric > 0) {
    return numeric > 1e14 ? numeric / 1000 : numeric < 1e11 ? numeric * 1000 : numeric
  }
  const parsed = typeof value === 'string' ? Date.parse(value) : NaN
  return Number.isFinite(parsed) ? parsed : null
}

function validValue(value: unknown): boolean {
  if (value === null || value === undefined || value === '' || typeof value === 'boolean')
    return false
  if (typeof value === 'number') return Number.isFinite(value)
  if (typeof value !== 'string') return false
  return (
    !['nan', 'null', 'undefined', 'infinity', '-infinity'].includes(value.trim().toLowerCase()) &&
    value.trim() !== ''
  )
}

export function metricFor(
  point: DeviceMeasurement,
  snapshot: DeviceSnapshot | undefined,
  now: number,
): DeviceMetric {
  const raw = snapshot?.values[String(point.measurement_id)]
  const available = validValue(raw)
  const timestamp = measurementTime(snapshot?.timestamps[String(point.measurement_id)])
  let quality: DataQuality = 'fresh'
  if (!available) quality = 'missing'
  else if (!timestamp || timestamp > now + 5000) quality = 'unverified'
  else if (now - timestamp > DATA_STALE_AFTER_MS) quality = 'stale'
  const numeric = typeof raw === 'string' || typeof raw === 'number' ? Number(raw) : NaN
  const value = !available
    ? '—'
    : Number.isFinite(numeric)
      ? new Intl.NumberFormat('en-US', { maximumFractionDigits: 2 }).format(numeric)
      : String(raw)
  return {
    id: point.measurement_id,
    name: point.name,
    unit: point.unit ?? '',
    value,
    timestamp,
    available,
    quality,
  }
}

const preferredPoints: Partial<Record<DeviceKind, string[]>> = {
  hybrid: ['Inverter AC Output Power', 'PV Input Power', 'Battery Power', 'Battery SOC'],
  inverter: [
    'Total Power',
    'Energy Today',
    'DC Voltage',
    'DC Current',
    'AC Output Power',
    'Inverter AC Output Power',
  ],
  battery: ['SOC', 'Discharge Power', 'Charge Power', 'Total Voltage'],
  diesel: ['Diesel Power', 'Diesel Oil', 'Frequency'],
  meter: ['Total Active Power', 'Energy Today', 'Frequency'],
  load: ['Total Active Power', 'Load Power', 'Energy Today', 'Energy Used Today'],
  pcs: ['AC Power', 'Active Power', 'DC Power', 'SOC'],
}

function overviewMetrics(
  instance: DeviceInstance,
  product: DeviceProduct | undefined,
  snapshot: DeviceSnapshot | undefined,
  now: number,
): DeviceMetric[] {
  const points = product?.measurements ?? []
  const wanted = isPvGroup(instance.product_name)
    ? ['PV Power', 'PV Power (Array)', 'Energy Today']
    : preferredPoints[deviceKind(instance.product_name)]
  const selected = (wanted ?? []).flatMap((name) => {
    const point = points.find((p) => normalizeProductName(p.name) === normalizeProductName(name))
    return point ? [point] : []
  })
  return (selected.length ? selected : points.filter((p) => !/status|state/i.test(p.name)))
    .slice(0, 4)
    .map((p) => metricFor(p, snapshot, now))
}

export function overviewQuality(metrics: DeviceMetric[], connected: boolean): DataQuality {
  if (!metrics.length || metrics.every((p) => !p.available)) return 'missing'
  if (metrics.some((p) => p.quality === 'stale')) return 'stale'
  if (!connected) return 'disconnected'
  if (metrics.some((p) => !p.available)) return 'partial'
  if (metrics.some((p) => p.quality === 'unverified')) return 'unverified'
  return 'fresh'
}

/** Live feed connection for the overview table (WebSocket + instance M presence). */
export function connectionState(
  connected: boolean,
  metrics: DeviceMetric[],
): DeviceOverview['connectionState'] {
  if (!connected) {
    return { status: 'disconnected', text: 'Disconnected', tone: 'warning' }
  }
  if (metrics.some((metric) => metric.available)) {
    return { status: 'online', text: 'Online', tone: 'success' }
  }
  return { status: 'offline', text: 'Offline', tone: 'info' }
}

export function buildDeviceOverview(
  instances: DeviceInstance[],
  topology: DeviceTopologyFlow,
  products: Record<string, DeviceProduct>,
  snapshots: Record<number, DeviceSnapshot>,
  now: number,
  connected: boolean,
) {
  const inventory = new Map(instances.map((item) => [item.instance_id, item]))
  const nodeBindings = new Map<string, number>()
  const all = new Map<number, DeviceInstance>()
  for (const node of topology.nodes) {
    const id = node.data.instanceId
    if (typeof id !== 'number' || !Number.isInteger(id) || id <= 0) continue
    const instance = inventory.get(id)
    if (!instance) continue
    nodeBindings.set(node.id, id)
    all.set(id, instance)
  }
  const main = [...all.values()].filter(
    (item) => !isPvGroup(item.product_name) && !isGrouping(item.product_name),
  )
  const visible = new Set(main.map((item) => item.instance_id))
  const attachments = new Map<number, DeviceInstance[]>()
  const pvOwners = new Map<number, Set<number>>()
  const relations: DeviceRelation[] = []
  const relationKeys = new Set<string>()
  for (const edge of topology.edges) {
    const source = nodeBindings.get(edge.source)
    const target = nodeBindings.get(edge.target)
    if (source === undefined || target === undefined || source === target) continue
    for (const [pvId, ownerId] of [
      [source, target],
      [target, source],
    ]) {
      const pv = all.get(pvId)!
      const owner = all.get(ownerId)!
      if (
        isPvGroup(pv.product_name) &&
        ['hybrid', 'inverter'].includes(deviceKind(owner.product_name))
      ) {
        const owners = pvOwners.get(pvId) ?? new Set<number>()
        owners.add(ownerId)
        pvOwners.set(pvId, owners)
      }
    }
    if (!visible.has(source) || !visible.has(target)) continue
    const key = [source, target].sort((a, b) => a - b).join(':')
    if (!relationKeys.has(key)) {
      relations.push({ source, target })
      relationKeys.add(key)
    }
  }
  // A PV group is subordinate only when the saved graph identifies one inverter.
  // Never infer its owner from parent_id or from unrelated inventory records.
  for (const [pvId, owners] of pvOwners) {
    if (owners.size !== 1) continue
    const owner = [...owners][0]
    attachments.set(owner, [...(attachments.get(owner) ?? []), all.get(pvId)!])
  }
  const devices: DeviceOverview[] = main.map((item) => {
    const kind = deviceKind(item.product_name)
    const metrics = overviewMetrics(
      item,
      products[item.product_name],
      snapshots[item.instance_id],
      now,
    )
    const times = metrics.map((p) => p.timestamp).filter((t): t is number => t !== null)
    return {
      ...item,
      kind,
      typeLabel: kind === 'other' ? item.product_name : DEVICE_TYPES[kind],
      metrics,
      quality: overviewQuality(metrics, connected),
      updatedAt: times.length ? Math.min(...times) : null,
      connectionState: connectionState(connected, metrics),
      attachments: (attachments.get(item.instance_id) ?? []).map((pv) => ({
        ...pv,
        metrics: overviewMetrics(pv, products[pv.product_name], snapshots[pv.instance_id], now),
      })),
      relatedIds: relations.flatMap((r) =>
        r.source === item.instance_id
          ? [r.target]
          : r.target === item.instance_id
            ? [r.source]
            : [],
      ),
    }
  })
  return { devices, relations }
}

export function matchesDevice(device: DeviceOverview, search: string): boolean {
  const query = search.trim().toLowerCase()
  return (
    !query ||
    [
      device.instance_name,
      device.product_name,
      device.typeLabel,
      ...device.attachments.map((p) => p.instance_name),
    ].some((v) => v.toLowerCase().includes(query))
  )
}
