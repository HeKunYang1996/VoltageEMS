import type { DeviceMetric } from '@/types/deviceCenter'

export type MonitorTile = (
  | { kind: 'single'; id: number; metric: DeviceMetric }
  | { kind: 'phase' | 'group'; id: number; name: string; phases: DeviceMetric[] }
) & { group: string }

export const tileMetrics = (tile: MonitorTile): DeviceMetric[] =>
  tile.kind === 'single' ? [tile.metric] : tile.phases

const SERIES_COLORS = [
  ['--vt-color-chart-pv', '#69cbff'],
  ['--vt-color-success', '#52c41a'],
  ['--vt-color-warning', '#faad14'],
  ['--vt-color-primary', '#005ee8'],
  ['--vt-color-chart-dg', '#f6c85f'],
  ['--vt-color-danger', '#ff4d4f'],
]
export function monitorSeriesColor(index: number): string {
  const [token, fallback] = SERIES_COLORS[index % SERIES_COLORS.length]
  return typeof document === 'undefined'
    ? fallback
    : getComputedStyle(document.documentElement).getPropertyValue(token).trim() || fallback
}

const PHASES = ['A', 'B', 'C'] as const

/** Product libraries use both `Voltage A` and `A Phase Voltage`. */
function phaseOf(name: string): { base: string; phase: string } | null {
  const suffix = /^(.+?)\s+([ABC])$/.exec(name.trim())
  if (suffix) return { base: suffix[1], phase: suffix[2] }
  const prefix = /^([ABC])\s+Phase\s+(.+)$/i.exec(name.trim())
  if (prefix) return { base: prefix[2], phase: prefix[1].toUpperCase() }
  return null
}

/** Explicit displayGroup is authoritative, independent of names or featured points. */
export function buildMonitorLayout(metrics: DeviceMetric[], featuredIds: number[] = []) {
  const states = metrics.filter((metric) => metric.tone && !metric.group?.trim())
  const readings = metrics.filter((metric) => !states.includes(metric))
  const explicit = new Map<string, DeviceMetric[]>()
  for (const metric of readings) {
    const group = metric.group?.trim()
    if (group) explicit.set(group, [...(explicit.get(group) ?? []), metric])
  }
  // Retain the existing A/B/C shorthand only for points without an explicit group.
  const sets = new Map<string, Map<string, DeviceMetric>>()
  for (const metric of readings) {
    const match =
      metric.group?.trim() || featuredIds.includes(metric.id) ? null : phaseOf(metric.name)
    if (!match) continue
    const set = sets.get(match.base) ?? new Map<string, DeviceMetric>()
    set.set(match.phase, metric)
    sets.set(match.base, set)
  }
  const merged = new Map<number, string>()
  for (const [name, set] of sets)
    if (PHASES.every((phase) => set.has(phase)))
      for (const phase of PHASES) merged.set(set.get(phase)!.id, name)

  const tiles: MonitorTile[] = []
  const used = new Set<number>()
  for (const metric of readings) {
    if (used.has(metric.id)) continue
    const group = metric.group?.trim() ?? ''
    const phaseName = merged.get(metric.id)
    if (group) {
      const members = explicit.get(group)!
      tiles.push({ kind: 'group', id: members[0].id, name: group, phases: members, group })
      members.forEach((member) => used.add(member.id))
    } else if (phaseName) {
      const set = sets.get(phaseName)!
      const members = PHASES.map((phase) => set.get(phase)!)
      tiles.push({ kind: 'phase', id: members[0].id, name: phaseName, phases: members, group: '' })
      members.forEach((member) => used.add(member.id))
    } else {
      tiles.push({ kind: 'single', id: metric.id, metric, group: '' })
      used.add(metric.id)
    }
  }
  const featured = (tile: MonitorTile) =>
    tileMetrics(tile).some((metric) => featuredIds.includes(metric.id))
  return { states, tiles: [...tiles.filter(featured), ...tiles.filter((tile) => !featured(tile))] }
}

/** The grid uses the same base unit for value tiles and expanded charts. */
export function monitorColumns(width: number, unit = 100) {
  const gap = Math.max(12, 0.16 * unit)
  const tileWidth = Math.max(160, 2.2 * unit)
  return Math.max(1, Math.min(6, Math.floor((width + gap) / (tileWidth + gap) + 1e-9)))
}
export function chartSpan(columns: number) {
  return { columns: Math.min(2, Math.max(1, columns)), rows: 2 }
}
export function propertyIconName(name: string) {
  const value = name.toLowerCase().replace(/[_-]/g, ' ')
  if (/efficien|效率/.test(value)) return 'TrendCharts'
  if (/voltage|电压/.test(value)) return 'Odometer'
  if (/current|电流/.test(value)) return 'Connection'
  if (/frequency|频率/.test(value)) return 'Timer'
  if (/power|功率/.test(value)) return 'Lightning'
  if (/capacity|energy|容量|电量/.test(value)) return 'Coin'
  if (/temperature|温度/.test(value)) return 'Sunny'
  if (/time|runtime|时间|时长/.test(value)) return 'Clock'
  if (/count|number|数量|个数/.test(value)) return 'Grid'
  if (/voltage|soc|soh|电池/.test(value)) return 'Odometer'
  if (/manufacturer|brand|厂家/.test(value)) return 'OfficeBuilding'
  if (/angle|azimuth|tilt|角度/.test(value)) return 'Compass'
  return 'Document'
}
export function hasPropertyValue(value: unknown) {
  return value !== null && value !== undefined && (typeof value !== 'string' || value.trim() !== '')
}
export function propertyDisplay(value: unknown) {
  if (!hasPropertyValue(value)) return '—'
  return typeof value === 'object' ? JSON.stringify(value) : String(value)
}
