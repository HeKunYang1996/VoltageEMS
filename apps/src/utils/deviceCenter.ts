import type { InstancePointList } from '@/types/deviceConfiguration'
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
import {
  ENUM_EMPTY_LABEL,
  formatEnumReading,
  getDisplayGroup,
  isEnumPoint,
  isMonitorVisible,
} from '@/utils/pointEnum'

export const DATA_STALE_AFTER_MS = 60_000
export const normalizeProductName = (value: string) => value.toLowerCase().replace(/[^a-z0-9]/g, '')
export const isPvGroup = (name: string) =>
  ['pvgroup', 'pvdcdc'].includes(normalizeProductName(name))
const isGrouping = (name: string) =>
  ['station', 'environment', 'env', 'ess', 'generator'].includes(normalizeProductName(name))

export const DEVICE_TYPES: Record<DeviceKind, string> = {
  pv: 'PV group',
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
  stale: 'Data outdated',
  partial: 'Partial data',
  unverified: 'Time unknown',
  missing: 'No data',
  disconnected: 'Disconnected',
}

export const qualityLabel = (quality: DataQuality): string => QUALITY_LABELS[quality]

/** Split products (`Three_Phase_PCS`) share the kind of their base product (`PCS`). */
const stripPhase = (key: string) => key.replace(/^(single|three)phase/, '')

function kindFromKey(key: string): DeviceKind {
  if (['pvgroup', 'pvdcdc', 'pv'].includes(key)) return 'pv'
  if (key === 'hybridinverter') return 'hybrid'
  if (['acinverter', 'pvinverter'].includes(key)) return 'inverter'
  if (['battery', 'batterybank', 'bms'].includes(key)) return 'battery'
  if (key === 'pcs') return 'pcs'
  if (['diesel', 'dieselgenerator'].includes(key)) return 'diesel'
  if (key.includes('meter')) return 'meter'
  if (key.includes('load')) return 'load'
  return 'other'
}

/** Prefer the product catalog `type` (e.g. PCS, PV); fall back to the product name. */
export function deviceKind(name: string, type?: string | null): DeviceKind {
  if (type) {
    const fromType = kindFromKey(normalizeProductName(type))
    if (fromType !== 'other') return fromType
  }
  return kindFromKey(stripPhase(normalizeProductName(name)))
}

/** Local product illustrations; resolved via `getProductInstanceImageUrl`. */
export function deviceImageFileForProduct(productName: string): string | undefined {
  const exact = imageFileForKey(normalizeProductName(productName))
  return exact ?? imageFileForKey(stripPhase(normalizeProductName(productName)))
}

function imageFileForKey(key: string): string | undefined {
  const files: Record<string, string> = {
    hybridinverter: 'hybrid-inverter.svg',
    acinverter: 'ac-inverter.svg',
    pvinverter: 'ac-inverter.svg',
    pvgroup: 'pv-group.svg',
    pvdcdc: 'pv-group.svg',
    battery: 'battery.svg',
    batterybank: 'battery.svg',
    bms: 'battery.svg',
    pcs: 'pcs.svg',
    diesel: 'diesel.svg',
    dieselgenerator: 'diesel.svg',
    meter: 'meter.svg',
    singlephaseload: 'single-phase-load.svg',
    threephaseload: 'three-phase-load.svg',
    hvacload: 'hvac-load.svg',
    evchargingload: 'ev-charging-load.svg',
    distributionboard: 'switchboard.svg',
    env: 'environment.svg',
    environment: 'environment.svg',
    station: 'station.svg',
  }
  return files[key]
}

/** Accept source timestamps in seconds, milliseconds, microseconds or ISO form. Never use receipt time. */
export function measurementTime(value: unknown): number | null {
  if (value === null || value === undefined || value === '') return null
  const numeric = typeof value === 'number' || typeof value === 'string' ? Number(value) : NaN
  if (Number.isFinite(numeric)) {
    if (numeric <= 0) return null
    return numeric > 1e14 ? numeric / 1000 : numeric < 1e11 ? numeric * 1000 : numeric
  }
  const parsed = typeof value === 'string' ? Date.parse(value) : NaN
  return Number.isFinite(parsed) ? parsed : null
}

const UNIT_SPELLING: Record<string, string> = {
  w: 'W',
  kw: 'kW',
  mw: 'MW',
  wh: 'Wh',
  kwh: 'kWh',
  mwh: 'MWh',
  va: 'VA',
  kva: 'kVA',
  var: 'var',
  kvar: 'kvar',
  v: 'V',
  kv: 'kV',
  a: 'A',
  ma: 'mA',
  hz: 'Hz',
}

/** Product definitions mix cases (`kw`, `KWh`); display SI spelling. */
export const normalizeUnit = (unit: string | null | undefined): string => {
  const trimmed = (unit ?? '').trim()
  return UNIT_SPELLING[trimmed.toLowerCase()] ?? trimmed
}

/**
 * Fallback for state points that are not yet declared as `type: "enum"`; only codes with an
 * unambiguous meaning are translated. For enum points the labels come from `enumData` and
 * this table only supplies the tone.
 */
interface StateLabel {
  label: string
  tone: NonNullable<DeviceMetric['tone']>
}
const STATE_LABELS: Record<string, Record<number, StateLabel>> = {
  'start stop status': {
    0: { label: 'Stopped', tone: 'info' },
    1: { label: 'Running', tone: 'success' },
  },
  'grid status': {
    0: { label: 'Off-grid', tone: 'warning' },
    1: { label: 'On-grid', tone: 'success' },
  },
  // Provisional codes until the product library defines them.
  direction: {
    0: { label: 'Charging', tone: 'success' },
    1: { label: 'Discharging', tone: 'warning' },
  },
  'charge discharge status': {
    0: { label: 'Idle', tone: 'info' },
    1: { label: 'Charging', tone: 'success' },
    2: { label: 'Discharging', tone: 'warning' },
  },
}

/** Today: `13:48:54`; this year: `10/22 08:40`; older: `2025/10/22 08:40`. Browser local time. */
export function formatSampleClock(timestamp: number, now: number = Date.now()): string {
  const date = new Date(timestamp)
  const today = new Date(now)
  const pad = (n: number) => String(n).padStart(2, '0')
  const clock = `${pad(date.getHours())}:${pad(date.getMinutes())}`
  if (date.toDateString() === today.toDateString()) return `${clock}:${pad(date.getSeconds())}`
  const day = `${pad(date.getMonth() + 1)}/${pad(date.getDate())}`
  return date.getFullYear() === today.getFullYear()
    ? `${day} ${clock}`
    : `${date.getFullYear()}/${day} ${clock}`
}

function validValue(value: unknown): boolean {
  if (value === null || value === undefined || value === '' || typeof value === 'boolean')
    return false
  if (typeof value === 'number') return Number.isFinite(value)
  if (typeof value !== 'string') return false
  return (
    !['-', '—', '–', '--', 'n/a', 'nan', 'null', 'undefined', 'infinity', '-infinity'].includes(
      value.trim().toLowerCase(),
    ) && value.trim() !== ''
  )
}

/** Tone for enum labels comes from the known state vocabulary; unknown labels stay neutral. */
function enumTone(pointName: string, label: string): NonNullable<DeviceMetric['tone']> {
  const normalized = label.trim().toLowerCase()
  const own = Object.values(STATE_LABELS[pointName.trim().toLowerCase()] ?? {})
  const all = Object.values(STATE_LABELS).flatMap((states) => Object.values(states))
  return [...own, ...all].find((state) => state.label.toLowerCase() === normalized)?.tone ?? 'info'
}

/**
 * inst M pushes the enum key for enum points (null when unmapped/expired). The key is
 * resolved through the point's enumData; a key without a matching option counts as missing.
 */
function enumMetric(
  point: DeviceMeasurement,
  reading: unknown,
  timestamp: number | null,
  quality: DataQuality,
): DeviceMetric {
  const label = formatEnumReading(point, reading)
  const available = label !== ENUM_EMPTY_LABEL
  return {
    id: point.measurement_id,
    name: point.name,
    unit: '',
    value: label,
    timestamp,
    available,
    quality: available ? quality : 'missing',
    // Enum points always render in the state strip, including while unmapped.
    tone: available ? enumTone(point.name, label) : 'info',
  }
}

export function metricFor(
  point: DeviceMeasurement,
  snapshot: DeviceSnapshot | undefined,
  now: number,
): DeviceMetric {
  const metric = baseMetricFor(point, snapshot, now)
  const group = getDisplayGroup(point.attr)
  return group ? { ...metric, group } : metric
}

function baseMetricFor(
  point: DeviceMeasurement,
  snapshot: DeviceSnapshot | undefined,
  now: number,
): DeviceMetric {
  const raw = snapshot?.values[String(point.measurement_id)]
  const rawTimestamp = snapshot?.timestamps[String(point.measurement_id)]
  // A zero source timestamp denotes an uncollected point, even if its default value is zero.
  const uncollected =
    rawTimestamp === 0 ||
    (typeof rawTimestamp === 'string' && rawTimestamp.trim() !== '' && Number(rawTimestamp) === 0)
  const available = validValue(raw) && !uncollected
  const timestamp = measurementTime(rawTimestamp)
  let quality: DataQuality = 'fresh'
  if (!available) quality = 'missing'
  else if (!timestamp || timestamp > now + 5000) quality = 'unverified'
  else if (now - timestamp > DATA_STALE_AFTER_MS) quality = 'stale'
  if (isEnumPoint(point)) return enumMetric(point, available ? raw : null, timestamp, quality)
  const numeric = typeof raw === 'string' || typeof raw === 'number' ? Number(raw) : NaN
  const state = available ? STATE_LABELS[point.name.trim().toLowerCase()]?.[numeric] : undefined
  const value = !available
    ? '—'
    : state
      ? state.label
      : Number.isFinite(numeric)
        ? new Intl.NumberFormat('en-US', { maximumFractionDigits: 2 }).format(numeric)
        : String(raw)
  return {
    id: point.measurement_id,
    name: point.name,
    unit: available && !state ? normalizeUnit(point.unit) : '',
    value,
    timestamp,
    available,
    quality,
    ...(state ? { tone: state.tone } : {}),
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
  diesel: ['Diesel Power', 'Fuel Level', 'Frequency'],
  meter: ['Total Active Power', 'Energy Today', 'Frequency'],
  load: ['Total Active Power', 'Load Power', 'Energy Today', 'Energy Used Today'],
  pcs: ['Total Power', 'AC Power', 'Active Power', 'DC Power', 'SOC'],
}

function overviewMetrics(
  instance: DeviceInstance,
  product: DeviceProduct | undefined,
  snapshot: DeviceSnapshot | undefined,
  now: number,
): DeviceMetric[] {
  const points = (product?.measurements ?? []).filter((p) => isMonitorVisible(p.attr))
  const wanted = isPvGroup(instance.product_name)
    ? ['PV Power', 'PV Power (Array)', 'Energy Today']
    : preferredPoints[deviceKind(instance.product_name, product?.type)]
  const selected = (wanted ?? []).flatMap((name) => {
    const point =
      points.find((p) => normalizeProductName(p.name) === normalizeProductName(name)) ??
      (name === 'Fuel Level'
        ? points.find((p) => normalizeProductName(p.name) === 'dieseloil')
        : undefined)
    return point ? [point] : []
  })
  return (
    selected.length
      ? selected
      : points.filter((p) => !isEnumPoint(p) && !/status|state/i.test(p.name))
  )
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

/** EMS connectivity describes data completeness, not physical channel connectivity. */
export function connectionState(
  states: Array<boolean | null | undefined>,
): DeviceOverview['connectionState'] {
  const available = states.filter((state) => state === true).length
  if (!available) return { status: 'disconnected', text: 'Disconnected', tone: 'danger' }
  if (available === states.length)
    return { status: 'connected', text: 'Connected', tone: 'success' }
  return { status: 'partial', text: 'Partially connected', tone: 'warning' }
}

/** Every defined M/A point counts, including hidden, disabled and unbound points. */
export function devicePointAvailability(
  points: InstancePointList | undefined,
  measurements: DeviceSnapshot | undefined,
  actions: DeviceSnapshot | undefined,
  now: number,
  receiving: boolean,
): boolean[] {
  if (!points) return []
  return [
    ...points.measurements.map((point) => ({
      point,
      id: point.measurement_id,
      snapshot: measurements,
    })),
    ...points.actions.map((point) => ({ point, id: point.action_id, snapshot: actions })),
  ].map(({ point, id, snapshot }) => {
    const route = point.routing
    const bound =
      route?.enabled === true &&
      typeof route.channel_id === 'number' &&
      Number.isInteger(route.channel_id) &&
      route.channel_id > 0 &&
      typeof route.channel_point_id === 'number' &&
      Number.isInteger(route.channel_point_id) &&
      route.channel_point_id >= 0 &&
      ['T', 'S', 'C', 'A'].includes(route.channel_type ?? '')
    if (!receiving || !bound) return false
    const key = String(id)
    const value = snapshot?.values[key]
    const ts = measurementTime(snapshot?.timestamps[key])
    return (
      (validValue(value) || typeof value === 'boolean') &&
      ts !== null &&
      ts <= now + 5000 &&
      now - ts <= DATA_STALE_AFTER_MS
    )
  })
}

export function buildDeviceOverview(
  instances: DeviceInstance[],
  topology: DeviceTopologyFlow,
  products: Record<string, DeviceProduct>,
  snapshots: Record<number, DeviceSnapshot>,
  now: number,
  connected: boolean,
  pointStates: Record<number, Array<boolean | null | undefined>> = {},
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
  const main = [...all.values()].filter((item) => !isGrouping(item.product_name))
  const visible = new Set(main.map((item) => item.instance_id))
  const relations: DeviceRelation[] = []
  const relationKeys = new Set<string>()
  for (const edge of topology.edges) {
    const source = nodeBindings.get(edge.source)
    const target = nodeBindings.get(edge.target)
    if (source === undefined || target === undefined || source === target) continue
    if (!visible.has(source) || !visible.has(target)) continue
    const key = [source, target].sort((a, b) => a - b).join(':')
    if (!relationKeys.has(key)) {
      relations.push({ source, target })
      relationKeys.add(key)
    }
  }

  function toOverview(item: DeviceInstance, related: number[]): DeviceOverview {
    const product = products[item.product_name]
    const kind = deviceKind(item.product_name, product?.type)
    const metrics = overviewMetrics(item, product, snapshots[item.instance_id], now)
    const times = metrics.map((p) => p.timestamp).filter((t): t is number => t !== null)
    return {
      ...item,
      kind,
      typeLabel: isPvGroup(item.product_name)
        ? 'PV group'
        : kind === 'other'
          ? product?.displayName?.trim() || item.product_name
          : DEVICE_TYPES[kind],
      productType: product?.type?.trim() || null,
      metrics,
      quality: overviewQuality(metrics, connected),
      updatedAt: times.length ? Math.min(...times) : null,
      connectionState: connectionState(pointStates[item.instance_id] ?? []),
      attachments: [],
      relatedIds: related,
    }
  }

  const devices: DeviceOverview[] = main.map((item) =>
    toOverview(
      item,
      relations.flatMap((r) =>
        r.source === item.instance_id
          ? [r.target]
          : r.target === item.instance_id
            ? [r.source]
            : [],
      ),
    ),
  )

  return { devices, relations, topologyDevices: devices, topologyRelations: relations }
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
