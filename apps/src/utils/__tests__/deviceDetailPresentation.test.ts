import { describe, expect, it } from 'vitest'
import {
  buildMonitorLayout,
  monitorColumns,
  chartSpan,
  propertyDisplay,
  propertyIconName,
} from '../deviceDetailPresentation'
import type { DeviceMetric } from '@/types/deviceCenter'

const reading = (id: number, name: string, extra: Partial<DeviceMetric> = {}): DeviceMetric => ({
  id,
  name,
  value: '1',
  unit: 'V',
  timestamp: 1,
  available: true,
  quality: 'fresh',
  ...extra,
})

describe('monitor tiles', () => {
  it('merges complete A/B/C sets in both naming styles and lifts states out', () => {
    const { states, tiles } = buildMonitorLayout([
      reading(1, 'Total Power'),
      reading(2, 'Voltage A'),
      reading(3, 'Voltage B'),
      reading(4, 'Voltage C'),
      reading(5, 'A Phase Current'),
      reading(6, 'B Phase Current'),
      reading(7, 'C Phase Current'),
      reading(8, 'Start Stop Status', { value: 'Running', tone: 'success' }),
    ])
    expect(states.map((s) => s.name)).toEqual(['Start Stop Status'])
    expect(tiles.map((t) => (t.kind === 'phase' ? `${t.name}×3` : t.metric.name))).toEqual([
      'Total Power',
      'Voltage×3',
      'Current×3',
    ])
  })

  it('keeps incomplete sets and featured points as single tiles', () => {
    const { tiles } = buildMonitorLayout(
      [
        reading(1, 'Power A'),
        reading(2, 'Power B'),
        reading(3, 'Power C'),
        reading(4, 'Current A'),
      ],
      [1],
    )
    expect(tiles.every((t) => t.kind === 'single')).toBe(true)
    expect(tiles).toHaveLength(4)
  })
})

describe('detail monitoring layout', () => {
  it('calculates grid columns with the same responsive tile width and gap', () => {
    expect(monitorColumns(100)).toBe(1)
    expect(monitorColumns(455)).toBe(1)
    expect(monitorColumns(456)).toBe(2)
    expect(monitorColumns(928)).toBe(4)
    expect(monitorColumns(464, 50)).toBe(2)
    expect(monitorColumns(1600)).toBe(6)
    expect(monitorColumns(2400)).toBe(6)
    expect(monitorColumns(1240, 75)).toBe(6)
  })
  it('uses exactly four base cells for a chart and fits a single-column viewport', () => {
    expect(chartSpan(4)).toEqual({ columns: 2, rows: 2 })
    expect(chartSpan(1)).toEqual({ columns: 1, rows: 2 })
  })
})
describe('property presentation', () => {
  it('prioritizes specific quantities and supports snake case and Chinese names', () => {
    expect(propertyIconName('Max Battery Charge Power')).toBe('Lightning')
    expect(propertyIconName('rated_voltage')).toBe('Odometer')
    expect(propertyIconName('Charge Efficiency')).toBe('TrendCharts')
    expect(propertyIconName('额定电流')).toBe('Connection')
    expect(propertyIconName('Unrecognized property')).toBe('Document')
  })
  it('preserves zero and false and distinguishes unconfigured properties', () => {
    expect(propertyDisplay(0)).toBe('0')
    expect(propertyDisplay(false)).toBe('false')
    expect(propertyDisplay(null)).toBe('—')
    expect(propertyDisplay(undefined)).toBe('—')
    expect(propertyDisplay('')).toBe('—')
    expect(propertyDisplay('   ')).toBe('—')
  })
})

describe('display groups', () => {
  const metric = (id: number, name: string, group?: string): DeviceMetric => ({
    id,
    name,
    unit: 'V',
    value: '1',
    timestamp: null,
    available: true,
    quality: 'fresh',
    ...(group ? { group } : {}),
  })

  it('keeps featured tiles first and pulls each display group together', () => {
    const { tiles } = buildMonitorLayout(
      [
        metric(1, 'Power'),
        metric(2, 'DC Voltage', 'DC'),
        metric(3, 'Energy'),
        metric(4, 'DC Current', 'DC'),
      ],
      [3],
    )
    expect(tiles.find((tile) => tile.kind === 'group')?.phases.map((metric) => metric.id)).toEqual([
      2, 4,
    ])
    expect(tiles.map((tile) => [tile.id, tile.group])).toEqual([
      [3, ''],
      [1, ''],
      [2, 'DC'],
    ])
  })
})

describe('one card per displayGroup', () => {
  it('merges L1/L2/L3 by the explicit attribute, without relying on their names', () => {
    const metrics = [
      reading(1, 'L1 Voltage', { group: 'AC Voltage' }),
      reading(2, 'L2 Voltage', { group: 'AC Voltage' }),
      reading(3, 'L3 Voltage', { group: 'AC Voltage' }),
    ]
    const { tiles } = buildMonitorLayout(metrics)
    expect(tiles).toHaveLength(1)
    expect(tiles[0]).toMatchObject({ kind: 'group', name: 'AC Voltage', phases: metrics })
  })
  it('keeps a featured member with its complete group and promotes the whole card', () => {
    const { tiles } = buildMonitorLayout(
      [
        reading(10, 'Power'),
        reading(1, 'L1', { group: 'Voltage' }),
        reading(2, 'L2', { group: 'Voltage' }),
        reading(3, 'L3', { group: 'Voltage' }),
      ],
      [2],
    )
    expect(tiles.map((tile) => tile.id)).toEqual([1, 10])
    expect(tiles[0]).toMatchObject({ kind: 'group', phases: [{ id: 1 }, { id: 2 }, { id: 3 }] })
  })
  it('keeps independent explicit groups separate and keeps each point exactly once', () => {
    const { tiles } = buildMonitorLayout([
      reading(1, 'Voltage A', { group: ' AC ' }),
      reading(2, 'Voltage B', { group: 'DC' }),
      reading(3, 'Voltage C', { group: 'AC' }),
      reading(4, 'Current'),
    ])
    expect(
      tiles.map((tile) =>
        tile.kind === 'single' ? tile.metric.id : tile.phases.map((metric) => metric.id),
      ),
    ).toEqual([[1, 3], [2], 4])
  })
})
