import type { DeviceKind, DeviceMetric } from '@/types/deviceCenter'

/** Group named product points for display; never infer wiring or operating state. */
export function deviceDetailGroups(metrics: DeviceMetric[], kind: DeviceKind = 'other') {
  if (!metrics.length) return []
  if (kind !== 'hybrid' && kind !== 'inverter') return [{ title: 'Measurements', metrics }]
  const groups = [
    { title: 'AC output', match: /\bac\b|grid|frequency|power factor|phase/i },
    { title: 'PV input', match: /\bpv\b|mppt|solar/i },
    { title: 'Battery', match: /battery|\bsoc\b|\bsoh\b|charge|discharge|cell/i },
    { title: 'Temperature', match: /temperature|thermal/i },
    { title: 'Other measurements', match: /./ },
  ]
  const buckets = groups.map((group) => ({ title: group.title, metrics: [] as DeviceMetric[] }))
  for (const metric of metrics) {
    const index = groups.findIndex((group) => group.match.test(metric.name))
    buckets[index < 0 ? buckets.length - 1 : index]!.metrics.push(metric)
  }
  return buckets.filter((group) => group.metrics.length)
}

export function formatDeviceSample(timestamp: number | null) {
  return timestamp
    ? new Date(timestamp).toLocaleString([], {
        year: 'numeric',
        month: '2-digit',
        day: '2-digit',
        hour: '2-digit',
        minute: '2-digit',
        second: '2-digit',
        hour12: false,
      })
    : 'Unavailable'
}
