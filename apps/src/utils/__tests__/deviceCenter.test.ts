import { describe, expect, it } from 'vitest'
import {
  buildDeviceOverview,
  measurementTime,
  metricFor,
  overviewQuality,
  matchesDevice,
  connectionState,
  deviceKind,
  deviceImageFileForProduct,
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
  it.each(['Fuel Level', 'Diesel Oil'])('shows diesel fuel level from a %s point', (name) => {
    const diesel = { instance_id: 6, instance_name: 'Generator', product_name: 'Diesel' }
    const result = buildDeviceOverview(
      [diesel],
      { nodes: [{ id: 'node-6', data: { instanceId: 6 } }], edges: [] },
      {
        Diesel: {
          product_name: 'Diesel',
          measurements: [
            { measurement_id: 1, name: 'Diesel Power', unit: 'kW' },
            { measurement_id: 13, name, unit: '%' },
          ],
        },
      },
      { 6: { values: { '13': 64 }, timestamps: { '13': now } } },
      now,
      true,
    )

    expect(result.devices[0].metrics[1]).toMatchObject({ id: 13, value: '64', unit: '%' })
  })

  it('shows every saved topology device including PV as an independent device', () => {
    const outside = {
      instance_id: 99,
      instance_name: 'Unused PV',
      product_name: 'PV_Group',
      parent_id: 1,
    }
    const outsideMeter = { instance_id: 100, instance_name: 'Unused Meter', product_name: 'Meter' }
    const result = overview([...instances, outside, outsideMeter])
    expect(result.devices.map((d) => d.instance_id)).toEqual([2, 3, 4, 5])
    expect(result.devices.every((device) => device.attachments.length === 0)).toBe(true)
    expect(result.devices.find((device) => device.instance_id === 3)).toMatchObject({
      kind: 'pv',
      typeLabel: 'PV group',
      relatedIds: [2],
    })
    expect(result.devices[0].relatedIds).toEqual([3, 4])
    expect(result.relations).toEqual([
      { source: 3, target: 2 },
      { source: 2, target: 4 },
    ])
    expect(result.topologyDevices.map((d) => d.instance_id).sort((a, b) => a - b)).toEqual([
      2, 3, 4, 5,
    ])
    expect(result.topologyRelations).toContainEqual({ source: 3, target: 2 })
    expect(
      matchesDevice(result.devices.find((device) => device.instance_id === 3)!, 'Roof PV'),
    ).toBe(true)
    expect(matchesDevice(result.devices[0], 'Roof PV')).toBe(false)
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
    expect(overview(values).devices[0].relatedIds).toEqual([3, 4])
    const disconnected = overview(instances, {}, { ...topology, edges: [] })
    expect(disconnected.devices[0].relatedIds).toEqual([])
    expect(disconnected.devices.some((device) => device.instance_id === 3)).toBe(true)
    expect(disconnected.relations).toEqual([])
  })

  it('keeps disconnected or shared PV devices accessible exactly once', () => {
    const values = [
      ...instances,
      { instance_id: 6, instance_name: 'Second inverter', product_name: 'AC_Inverter' },
    ]
    const flow = {
      nodes: [...topology.nodes, { id: 'node-6', data: { instanceId: 6 } }],
      edges: [...topology.edges, { source: 'node-3', target: 'node-6' }],
    }
    const result = overview(values, {}, flow)
    expect(result.devices.filter((device) => device.instance_id === 3)).toHaveLength(1)
    expect(result.devices.find((device) => device.instance_id === 3)?.relatedIds).toEqual([2, 6])
    expect(result.topologyDevices.filter((device) => device.instance_id === 3)).toHaveLength(1)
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
    expect(result.relations).toHaveLength(3)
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

  it('distinguishes zero from missing values and keeps communication unknown for missing values', () => {
    const point = { measurement_id: 41, name: 'Power', unit: 'kW' }
    for (const raw of [0, '0', '0.0', -1]) {
      expect(
        metricFor(point, { values: { '41': raw }, timestamps: { '41': now } }, now),
      ).toMatchObject({ available: true, unit: 'kW', quality: 'fresh' })
    }
    for (const raw of [undefined, null, '', ' ', '-', '—', '–', '--', 'N/A', ' NaN ', false]) {
      const snapshot = { values: { '41': raw }, timestamps: { '41': now } }
      expect(metricFor(point, snapshot, now)).toMatchObject({
        value: '—',
        available: false,
        unit: '',
        quality: 'missing',
      })
      expect(overview(instances, { 2: snapshot }).devices[0].connectionState.status).toBe('disconnected')
    }
    expect(
      overview(instances, { 2: { values: { '41': 0 }, timestamps: { '41': now } } }).devices[0]
        .connectionState.status,
    ).toBe('disconnected')
  })

  it('treats zero source timestamps as uncollected rather than a measured zero', () => {
    const point = { measurement_id: 41, name: 'Power', unit: 'kW' }
    for (const ts of [0, '0']) {
      for (const value of [0, '0', 12]) {
        const snapshot = { values: { '41': value }, timestamps: { '41': ts } }
        expect(metricFor(point, snapshot, now)).toMatchObject({
          value: '—',
          unit: '',
          available: false,
          timestamp: null,
          quality: 'missing',
        })
        expect(overview(instances, { 2: snapshot }).devices[0].connectionState.status).toBe(
          'disconnected',
        )
      }
      expect(measurementTime(ts)).toBeNull()
    }
    expect(metricFor(point, { values: { '41': 0 }, timestamps: { '41': now } }, now)).toMatchObject(
      { value: '0', unit: 'kW', available: true, quality: 'fresh' },
    )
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

  it('aggregates complete, partial and unavailable EMS data', () => {
    expect(connectionState([true, true])).toMatchObject({ status: 'connected', text: 'Connected' })
    expect(connectionState([true, false])).toMatchObject({ status: 'partial' })
    expect(connectionState([false, null])).toMatchObject({ status: 'disconnected' })
    for (const states of [[], [null], [false, undefined]])
      expect(connectionState(states)).toMatchObject({ status: 'disconnected' })
    expect(connectionState([true, undefined])).toMatchObject({ status: 'partial' })
    const snapshot = { 2: { values: { '41': 10 }, timestamps: { '41': now } } }
    expect(overview(instances, snapshot).devices[0].connectionState.status).toBe('disconnected')
    const result = buildDeviceOverview(instances, topology, products, snapshot, now, false, {
      2: [true],
      4: [false],
    })
    expect(result.devices[0].connectionState.status).toBe('connected')
    expect(result.devices.find((device) => device.instance_id === 4)?.connectionState.status).toBe(
      'disconnected',
    )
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

describe('enum points and split products', () => {
  const ts = { '3': now - 1000 }
  const runState = {
    measurement_id: 3,
    name: 'Start Stop Status',
    type: 'enum',
    enumData: [
      { key: '1', label: 'Stopped', value: '11' },
      { key: '2', label: 'Running', value: '22' },
    ],
  }

  it('maps the pushed enum key to its label with a state tone', () => {
    const metric = metricFor(runState, { values: { '3': 2 }, timestamps: ts }, now)
    expect(metric).toMatchObject({ value: 'Running', available: true, tone: 'success', unit: '' })
  })

  it('treats null and unmatched keys as missing but keeps the metric in the state strip', () => {
    for (const reading of [null, 22]) {
      const metric = metricFor(runState, { values: { '3': reading }, timestamps: ts }, now)
      expect(metric).toMatchObject({ value: '—', available: false, quality: 'missing', tone: 'info' })
    }
  })

  it('carries displayGroup into the metric', () => {
    const metric = metricFor(
      { measurement_id: 103, name: 'DC Voltage', unit: 'V', attr: { displayGroup: 'DC' } },
      { values: { '103': 12 }, timestamps: { '103': now } },
      now,
    )
    expect(metric.group).toBe('DC')
  })

  it('resolves split single/three phase products by type or name', () => {
    expect(deviceKind('Three_Phase_PCS')).toBe('pcs')
    expect(deviceKind('Single_Phase_Diesel')).toBe('diesel')
    expect(deviceKind('Three_Phase_AC_Inverter')).toBe('inverter')
    expect(deviceKind('Custom_Box', 'PCS')).toBe('pcs')
    expect(deviceKind('PV_Group', 'PV')).toBe('pv')
    expect(deviceImageFileForProduct('Three_Phase_PCS')).toBe('pcs.svg')
    expect(deviceImageFileForProduct('Three_Phase_Load')).toBe('three-phase-load.svg')
  })
})
