import { describe, expect, it } from 'vitest'
import { layoutDeviceTopology } from '../topologyLayout'
import type { DeviceOverview, DeviceRelation } from '@/types/deviceCenter'

const metrics = {
  nodeWidth: 168,
  nodeHeight: 92,
  columnGap: 40,
  rowGap: 120,
  padding: 20,
}

function node(id: number, kind: DeviceOverview['kind']): DeviceOverview {
  return {
    instance_id: id,
    instance_name: `dev-${id}`,
    product_name: kind === 'meter' ? 'Meter' : kind === 'load' ? 'Single_Phase_Load' : 'Other',
    kind,
    typeLabel: kind,
    metrics: [],
    quality: 'missing',
    updatedAt: null,
    connectionState: { status: 'offline', text: 'Offline', tone: 'info' },
    attachments: [],
    relatedIds: [],
  }
}

describe('layoutDeviceTopology', () => {
  it('places upstream devices below the meter and downstream devices above it', () => {
    const devices = [node(1, 'meter'), node(2, 'inverter'), node(3, 'load'), node(4, 'pcs')]
    const relations = [
      { source: 2, target: 1 },
      { source: 1, target: 3 },
      { source: 4, target: 1 },
    ]
    const positions = layoutDeviceTopology(devices, relations, metrics)
    expect(positions[2].y).toBeGreaterThan(positions[1].y)
    expect(positions[4].y).toBe(positions[2].y)
    expect(positions[1].y).toBeGreaterThan(positions[3].y)
    expect(positions[2].x).toBeLessThan(positions[4].x)
    expect(positions[1].x).toBe((positions[2].x + positions[4].x) / 2)
  })

  it('lays out a directed chain bottom to top without a unique meter', () => {
    const positions = layoutDeviceTopology(
      [node(1, 'inverter'), node(2, 'pcs'), node(3, 'load')],
      [
        { source: 1, target: 2 },
        { source: 2, target: 3 },
      ],
      metrics,
    )
    expect(positions[1].y).toBeGreaterThan(positions[2].y)
    expect(positions[2].y).toBeGreaterThan(positions[3].y)
    expect(positions[1].x).toBe(positions[3].x)
  })

  it('keeps isolated peers spaced horizontally and handles an empty topology', () => {
    expect(layoutDeviceTopology([], [], metrics)).toEqual({})
    const positions = layoutDeviceTopology([node(1, 'inverter'), node(2, 'pcs')], [], metrics)
    expect(positions[1].y).toBe(positions[2].y)
    expect(positions[2].x - positions[1].x).toBeGreaterThanOrEqual(
      metrics.nodeWidth + metrics.columnGap,
    )
  })
  it('reserves a separate branch for three PV nodes so they align above their inverter', () => {
    const devices = [
      node(1, 'meter'),
      node(2, 'inverter'),
      node(3, 'pcs'),
      node(4, 'other'),
      node(5, 'other'),
      node(6, 'other'),
      node(7, 'battery'),
    ]
    const edges = [
      { source: 1, target: 2 },
      { source: 1, target: 3 },
      { source: 2, target: 4 },
      { source: 2, target: 5 },
      { source: 2, target: 6 },
      { source: 3, target: 7 },
    ]
    const p = layoutDeviceTopology(devices, edges, metrics)
    expect(p[2].x).toBe((p[4].x + p[6].x) / 2)
    expect(p[3].x).toBe(p[7].x)
    expect(p[6].x + metrics.nodeWidth).toBeLessThan(p[7].x)
    expect(p[1].y).toBeGreaterThan(p[2].y)
    expect(p[2].y).toBeGreaterThan(p[4].y)
  })
})
