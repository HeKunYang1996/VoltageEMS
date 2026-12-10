import { describe, expect, it } from 'vitest'
import { energyProfileMetrics, energyProfileStack } from '../statisticsEnergyProfile'
import { createStatisticsSample } from './fixtures/statisticsFixture'
import { resolveStatisticsRange, type EnergySource } from '../productionStatistics'

describe('energy supply/use grouping', () => {
  it('groups sample generation/discharge as supply and load/charge as use', () => {
    const range = resolveStatisticsRange('day', '2026-11-10', '', null)!
    const sample = createStatisticsSample(range)
    const metrics = energyProfileMetrics(sample.sources)
    expect(metrics.map((metric) => metric.name)).toEqual([
      'PV',
      'DG',
      'Load',
      'Battery charge',
      'Battery discharge',
    ])
    expect(
      metrics.filter((metric) => metric.stack === 'Supply').map((metric) => metric.key),
    ).toEqual(['pv', 'diesel', 'discharge'])
    expect(metrics.filter((metric) => metric.stack === 'Use').map((metric) => metric.key)).toEqual([
      'load',
      'charge',
    ])
  })
  it('keeps real DC energy out of the AC stacks and labels it explicitly', () => {
    const sources: EnergySource[] = [
      { id: 'pv', instanceId: 1, name: 'PV', key: 'pv', boundary: 'PV AC output', daily: false },
      {
        id: 'battery',
        instanceId: 2,
        name: 'Battery',
        key: 'discharge',
        boundary: 'Battery DC side',
        daily: false,
      },
    ]
    expect(energyProfileStack('pv', sources)).toBe('Supply')
    expect(energyProfileStack('discharge', sources)).toBe('discharge-separate')
    expect(
      energyProfileMetrics(sources).find((metric) => metric.key === 'discharge')!.name,
    ).toContain('(DC)')
    expect(energyProfileStack('charge', [])).toBe('charge-separate')
  })
})
