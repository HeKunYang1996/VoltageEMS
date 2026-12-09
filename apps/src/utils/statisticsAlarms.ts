import type { StatisticsRange } from './productionStatistics'

export interface StatisticsAlarmRecord {
  id: number
  rule_id: number
  service_type: string
  channel_id: number
  data_type: string
  point_id: number
  rule_name: string
  warning_level: number
  triggered_at: number | null
  recovered_at?: number | null
  event_type?: string
  device_name?: string | null
}
export const ALARM_LEVELS = [
  { level: 1, name: 'Critical', color: '#ff6868' },
  { level: 2, name: 'Warning', color: '#f6c85f' },
  { level: 3, name: 'Info', color: '#69cbff' },
  { level: 0, name: 'Other', color: '#a6b6d2' },
]
export function alarmEpisodeKey(row: StatisticsAlarmRecord) {
  return JSON.stringify([
    row.service_type,
    row.channel_id,
    row.rule_id,
    row.data_type,
    row.point_id,
    row.triggered_at,
  ])
}
/** Both legacy trigger/recovery pairs and recovery-only episodes share the original trigger time. */
export function summarizeStatisticsAlarms(
  active: StatisticsAlarmRecord[],
  events: StatisticsAlarmRecord[],
  range: StatisticsRange,
  now = Date.now(),
) {
  const end = Math.min(range.end, now)
  const episodes = new Map<string, StatisticsAlarmRecord & { active: boolean }>()
  for (const row of events) {
    if (
      row.triggered_at === null ||
      !Number.isFinite(row.triggered_at) ||
      row.triggered_at * 1000 < range.start ||
      row.triggered_at * 1000 >= end
    )
      continue
    const key = alarmEpisodeKey(row),
      previous = episodes.get(key)
    if (
      !previous ||
      (row.recovered_at != null &&
        (previous.recovered_at == null || row.recovered_at > previous.recovered_at))
    )
      episodes.set(key, { ...row, active: false })
  }
  for (const row of active) {
    if (
      row.triggered_at === null ||
      !Number.isFinite(row.triggered_at) ||
      row.triggered_at * 1000 < range.start ||
      row.triggered_at * 1000 >= end
    )
      continue
    const key = alarmEpisodeKey(row)
    // A recovery history row wins over an older active snapshot of that episode.
    if (episodes.get(key)?.recovered_at == null) episodes.set(key, { ...row, active: true })
  }
  const rows = [...episodes.values()]
    .map((row) => ({
      ...row,
      key: alarmEpisodeKey(row),
      levelName: ALARM_LEVELS.find((level) => level.level === row.warning_level)?.name ?? 'Other',
      recoveredInPeriod: row.recovered_at != null && row.recovered_at * 1000 < end,
    }))
    .sort(
      (a, b) =>
        (a.warning_level === 1 ? 0 : a.warning_level === 2 ? 1 : 2) -
          (b.warning_level === 1 ? 0 : b.warning_level === 2 ? 1 : 2) ||
        (b.triggered_at ?? 0) - (a.triggered_at ?? 0),
    )
  // The inst service channel ID is the stable device identity. A com channel or
  // an absent identity is not automatically a physical device.
  const devices = new Map<number, { id: number; name: string; total: number; critical: number }>()
  let unassigned = 0
  for (const row of rows) {
    if (row.service_type !== 'inst' || !Number.isInteger(row.channel_id) || row.channel_id <= 0) {
      unassigned++
      continue
    }
    let device = devices.get(row.channel_id)
    if (!device) {
      device = {
        id: row.channel_id,
        name: row.device_name || 'Unnamed device',
        total: 0,
        critical: 0,
      }
      devices.set(row.channel_id, device)
    }
    if (row.device_name && device.name === 'Unnamed device') device.name = row.device_name
    device.total++
    if (row.warning_level === 1) device.critical++
  }
  const deviceTop5 = [...devices.values()]
    .sort((a, b) => b.total - a.total || b.critical - a.critical || a.id - b.id)
    .slice(0, 5)
  return {
    rows,
    deviceTop5,
    unassigned,
    total: rows.length,
    critical: rows.filter((row) => row.warning_level === 1).length,
    activeNow: rows.filter((row) => row.active).length,
    recovered: rows.filter((row) => row.recoveredInPeriod).length,
    levels: ALARM_LEVELS.map((level) => ({
      ...level,
      value: rows.filter(
        (row) =>
          (ALARM_LEVELS.some((item) => item.level === row.warning_level)
            ? row.warning_level
            : 0) === level.level,
      ).length,
    })),
  }
}
