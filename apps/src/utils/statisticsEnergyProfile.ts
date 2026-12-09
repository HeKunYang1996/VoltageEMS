import { STATISTICS_METRICS, type EnergyKey, type EnergySource } from './productionStatistics'

/** Stack energy only where the source metadata identifies an AC-side measurement. */
export function energyProfileStack(key: EnergyKey, sources: EnergySource[]) {
  const matching = sources.filter((source) => source.key === key)
  if (matching.length && matching.every((source) => /\bAC\b/.test(source.boundary)))
    return key === 'pv' || key === 'diesel' || key === 'discharge' ? 'Supply' : 'Use'
  return key + '-separate'
}
export function energyProfileMetrics(sources: EnergySource[]) {
  return STATISTICS_METRICS.map((metric) => {
    const stack = energyProfileStack(metric.key, sources)
    return {
      ...metric,
      stack,
      name:
        (metric.key === 'discharge'
          ? 'Battery discharge'
          : metric.key === 'charge'
            ? 'Battery charge'
            : metric.short) +
        (stack.endsWith('-separate') &&
        sources.some((source) => source.key === metric.key && /\bDC\b/.test(source.boundary))
          ? ' (DC)'
          : ''),
    }
  })
}
