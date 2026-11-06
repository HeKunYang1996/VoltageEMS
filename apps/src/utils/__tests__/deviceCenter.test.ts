import { describe, expect, it } from 'vitest'
import {
  buildDeviceOverview,
  measurementTime,
  metricFor,
  overviewQuality,
  matchesDevice,
} from '../deviceCenter'
import type {
  DeviceInstance,
  DeviceProduct,
  DeviceSnapshot,
  DeviceTopologyFlow,
} from '@/types/deviceCenter'

const now = Date.parse('2026-11-06T05:00:00Z')
const instances: DeviceInstance[] = [
  { instance_id: 1, instance_name: 'Site', product_name: 'Station' },
  { instance_id: 2, instance_name: 'Inverter A', product_name: 'Hybrid_Inverter', parent_id: 1 },
  { instance_id: 3, instance_name: 'Roof PV', product_name: 'PV_Group', parent_id: 2 },
  { instance_id: 4, instance_name: 'Battery', product_name: 'Battery', parent_id: 2 },
  { instance_id: 5, instance_name: 'Meter', product_name: 'Meter', parent_id: 1 },
]
const products: Record<string, DeviceProduct> = {
  Hybrid_Inverter: {
    product_name: 'Hybrid_Inverter',
    measurements: [
      { measurement_id: 41, name: 'Inverter AC Output Power', unit: 'kW' },
      { measurement_id: 19, name: 'Operating Status' },
    ],
  },
  PV_Group: {
    product_name: 'PV_Group',
    measurements: [{ measurement_id: 7, name: 'PV Power', unit: 'kW' }],
  },
}
const topology: DeviceTopologyFlow = {
  nodes: [2, 3, 4, 5].map((id) => ({ id: `node-${id}`, data: { instanceId: id } })),
  edges: [
    { source: 'node-3', target: 'node-2' },
    { source: 'node-2', target: 'node-4' },
  ],
}
function overview(
  values: DeviceInstance[] = instances,
  snapshots: Record<number, DeviceSnapshot> = {},
  flow = topology,
  connected = true,
) {
  return buildDeviceOverview(values, flow, products, snapshots, now, connected)
}

describe('device center data model', () => {
  it('shows and counts only saved topology devices, with PV subordinate to its connected inverter', () => {
    const outside = {
      instance_id: 99,
      instance_name: 'Unused PV',
      product_name: 'PV_Group',
      parent_id: 1,
    }
    const outsideMeter = { instance_id: 100, instance_name: 'Unused Meter', product_name: 'Meter' }
    const result = overview([...instances, outside, outsideMeter])
    expect(result.devices.map((d) => d.instance_id)).toEqual([2, 4, 5])
    expect(result.devices[0].attachments.map((p) => p.instance_name)).toEqual(['Roof PV'])
    expect(result.relations).toEqual([{ source: 2, target: 4 }])
    expect(matchesDevice(result.devices[0], 'Roof PV')).toBe(true)
  })

  it('never falls back to inventory when the saved topology is empty or unbound', () => {
    expect(overview(instances, {}, { nodes: [], edges: [] }).devices).toEqual([])
    expect(
      overview(instances, {}, { nodes: [{ id: 'unbound', data: { instanceId: null } }], edges: [] })
        .devices,
    ).toEqual([])
  })

  it('uses graph edges rather than parent_id, regardless of edge orientation', () => {
    const values = instances.map((i) => ({ ...i, parent_id: null }))
    expect(overview(values).devices[0].attachments[0].instance_id).toBe(3)
    const disconnected = overview(instances, {}, { ...topology, edges: [] })
    expect(disconnected.devices[0].attachments).toEqual([])
    expect(disconnected.relations).toEqual([])
  })

  it('keeps a shared battery once and preserves both configured inverter connections', () => {
    const values = [
      ...instances,
      { instance_id: 6, instance_name: 'Inverter B', product_name: 'AC_Inverter' },
    ]
    const flow = {
      nodes: [...topology.nodes, { id: 'node-6', data: { instanceId: 6 } }],
      edges: [
        ...topology.edges,
        { source: 'node-6', target: 'node-4' },
        { source: 'node-4', target: 'node-2' },
      ],
    }
    const result = overview(values, {}, flow)
    expect(result.devices.filter((d) => d.instance_id === 4)).toHaveLength(1)
    expect(result.devices.find((d) => d.instance_id === 4)?.relatedIds).toEqual([2, 6])
    expect(result.relations).toHaveLength(2)
  })

  it('uses product point IDs, preserves zero, and never invents values for missing data', () => {
    const result = overview(instances, { 2: { values: { '41': 0 }, timestamps: { '41': now } } })
    expect(result.devices[0].metrics[0]).toMatchObject({ id: 41, value: '0', quality: 'fresh' })
    expect(result.devices[1].quality).toBe('missing')
    expect(
      metricFor(
        { measurement_id: 8, name: 'Power' },
        { values: { '8': 'NaN' }, timestamps: { '8': now } },
        now,
      ).value,
    ).toBe('—')
  })

  it('does not treat socket message arrival as proof of a fresh sample', () => {
    const point = { measurement_id: 41, name: 'Power' }
    const noTime = metricFor(point, { values: { '41': 12.5 }, timestamps: {} }, now)
    const stale = metricFor(
      point,
      { values: { '41': 12.5 }, timestamps: { '41': now - 120_000 } },
      now,
    )
    expect(noTime.quality).toBe('unverified')
    expect(overviewQuality([noTime], true)).toBe('unverified')
    expect(overviewQuality([noTime, stale], true)).toBe('stale')
    expect(overviewQuality([{ ...noTime, quality: 'fresh' }], false)).toBe('disconnected')
  })

  it('derives connection state from websocket and readable measurements', () => {
    const live = overview(instances, {
      2: { values: { '41': 10 }, timestamps: { '41': now } },
    })
    expect(live.devices[0].connectionState).toMatchObject({ status: 'online', text: 'Online' })
    expect(live.devices[1].connectionState).toMatchObject({ status: 'offline', text: 'Offline' })
    const disconnected = overview(
      instances,
      { 2: { values: { '41': 10 }, timestamps: { '41': now } } },
      topology,
      false,
    )
    expect(disconnected.devices[0].connectionState).toMatchObject({
      status: 'disconnected',
      text: 'Disconnected',
    })
  })

  it('normalizes source timestamps and flags future samples', () => {
    expect(measurementTime(now / 1000)).toBe(now)
    expect(measurementTime(String(now))).toBe(now)
    expect(measurementTime(now * 1000)).toBe(now)
    expect(measurementTime(new Date(now).toISOString())).toBe(now)
    expect(measurementTime(null)).toBeNull()
    expect(
      metricFor(
        { measurement_id: 1, name: 'Power' },
        { values: { '1': 5 }, timestamps: { '1': now + 60_000 } },
        now,
      ).quality,
    ).toBe('unverified')
  })
})
