/** UI preview fixtures only. These are never substituted for a failed live request. */
export const HOUR_MS = 3_600_000
export type ForecastTarget = 'pv' | 'load'
export type ForecastScenario = 'ready' | 'collecting' | 'failed' | 'expired' | 'offline'
export interface ForecastPoint {
  ts: string
  predictedKw: number | null
  actualKw: number | null
}
export interface ForecastBatch {
  id: string
  generatedAt: string
  start: string
  end: string
  intervalMinutes: number
  series: Record<ForecastTarget, ForecastPoint[]>
}
export interface ForecastPreview {
  timeZone: string
  now: string
  current: ForecastBatch
  previous: ForecastBatch
}

export function formatForecastTime(
  value: string,
  timeZone: string,
  detail: 'time' | 'date' | 'full' = 'full',
): string {
  const date = new Date(value)
  if (!Number.isFinite(date.getTime())) return '—'
  return new Intl.DateTimeFormat('en-US', {
    timeZone,
    ...(detail !== 'time' ? ({ month: 'short', day: '2-digit' } as const) : {}),
    ...(detail !== 'date'
      ? ({ hour: '2-digit', minute: '2-digit', hourCycle: 'h23' } as const)
      : {}),
    ...(detail === 'full' ? ({ timeZoneName: 'shortOffset' } as const) : {}),
  }).format(date)
}

/** Hourly mean power integrated over complete, non-overlapping intervals. */
export function forecastEnergy(
  points: ForecastPoint[],
  start: string,
  end: string,
  intervalMinutes = 60,
): number | null {
  const from = Date.parse(start)
  const to = Date.parse(end)
  const step = intervalMinutes * 60_000
  if (
    !Number.isFinite(from) ||
    !Number.isFinite(to) ||
    !Number.isFinite(step) ||
    step <= 0 ||
    to <= from
  )
    return null
  const count = (to - from) / step
  if (!Number.isInteger(count)) return null
  const window = points
    .filter((point) => Date.parse(point.ts) >= from && Date.parse(point.ts) < to)
    .slice()
    .sort((a, b) => Date.parse(a.ts) - Date.parse(b.ts))
  if (window.length !== count) return null
  let energy = 0
  for (let index = 0; index < count; index++) {
    const point = window[index]!
    if (
      Date.parse(point.ts) !== from + index * step ||
      point.predictedKw == null ||
      !Number.isFinite(point.predictedKw) ||
      point.predictedKw < 0
    )
      return null
    energy += (point.predictedKw * intervalMinutes) / 60
  }
  return energy
}

function samplePower(ts: string, target: ForecastTarget): number {
  const hour = Number(
    new Intl.DateTimeFormat('en-US', {
      timeZone: 'America/New_York',
      hour: '2-digit',
      hourCycle: 'h23',
    }).format(new Date(ts)),
  )
  if (target === 'pv')
    return (
      Math.max(0, Math.sin(((hour - 6) * Math.PI) / 12)) * 83 * (hour >= 6 && hour <= 18 ? 1 : 0)
    )
  return 26 + 16 * Math.exp(-((hour - 9) ** 2) / 8) + 30 * Math.exp(-((hour - 19) ** 2) / 12)
}

export function createForecastPreview(now = Date.now()): ForecastPreview {
  const anchor = Math.floor(now / HOUR_MS) * HOUR_MS
  function batch(start: number, historical: boolean): ForecastBatch {
    const series = {} as Record<ForecastTarget, ForecastPoint[]>
    for (const target of ['pv', 'load'] as const) {
      series[target] = Array.from({ length: 24 }, (_, index) => {
        const ts = new Date(start + index * HOUR_MS).toISOString()
        const predicted = samplePower(ts, target)
        return {
          ts,
          predictedKw: Math.round(predicted * 10) / 10,
          actualKw:
            historical && index !== 7
              ? Math.round(predicted * (1 + Math.sin(index * 1.7) * 0.08) * 10) / 10
              : null,
        }
      })
    }
    return {
      id: historical ? 'sample-previous' : 'sample-current',
      generatedAt: new Date(start).toISOString(),
      start: new Date(start).toISOString(),
      end: new Date(start + 24 * HOUR_MS).toISOString(),
      intervalMinutes: 60,
      series,
    }
  }
  return {
    timeZone: 'America/New_York',
    now: new Date(anchor).toISOString(),
    current: batch(anchor, false),
    previous: batch(anchor - 24 * HOUR_MS, true),
  }
}
