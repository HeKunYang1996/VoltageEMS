import { describe, expect, it } from 'vitest'
import type { DeviceConnectionStatus, DeviceKind } from '@/types/deviceCenter'
import {
  groupHomeDevices,
  homeDeviceCategory,
  sampleConnectionState,
  visibleHomeDevices,
} from '@/utils/homeDeviceHealth'

const device = (
  id: number,
  product: string,
  status: DeviceConnectionStatus,
  productType?: string | null,
  kind?: DeviceKind,
) => ({
  instance_id: id,
  instance_name: `device_${id}`,
  product_name: product,
  productType,
  kind,
  connectionState: { status, text: status },
})

describe('homeDeviceCategory', () => {
  it('keeps a major category exposed as the catalog type', () => {
    expect(homeDeviceCategory(device(1, 'PCS', 'connected', 'ESS', 'pcs'))).toBe('ESS')
    expect(homeDeviceCategory(device(2, 'AC_Inverter', 'connected', 'Inverter', 'inverter'))).toBe(
      'Inverter',
    )
  })

  it('rolls fine-grained product types up to their major category', () => {
    expect(homeDeviceCategory(device(1, 'PCS', 'connected', 'PCS', 'pcs'))).toBe('ESS')
    expect(homeDeviceCategory(device(2, 'Battery', 'connected', 'Battery', 'battery'))).toBe('ESS')
    expect(
      homeDeviceCategory(device(3, 'AC_Inverter', 'connected', 'AC_Inverter', 'inverter')),
    ).toBe('Inverter')
    expect(
      homeDeviceCategory(
        device(4, 'Three_Phase_Hybrid_Inverter', 'connected', 'Hybrid_Inverter', 'hybrid'),
      ),
    ).toBe('Inverter')
    expect(homeDeviceCategory(device(5, 'PV_Group', 'connected', 'PV', 'pv'))).toBe('Generator')
    expect(homeDeviceCategory(device(6, 'Diesel', 'connected', 'Diesel', 'diesel'))).toBe(
      'Generator',
    )
  })

  it('falls back to the product kind when the catalog type is missing or unknown', () => {
    expect(homeDeviceCategory(device(1, 'Battery', 'connected', null, 'battery'))).toBe('ESS')
    expect(homeDeviceCategory(device(2, 'Mystery', 'connected', undefined, 'other'))).toBe('Other')
  })
})

describe('groupHomeDevices', () => {
  it('groups fine-grained products into the five major categories in panel order', () => {
    const { summary, groups } = groupHomeDevices([
      device(1, 'Meter', 'connected', 'Meter', 'meter'),
      device(2, 'Diesel', 'partial', 'Diesel', 'diesel'),
      device(3, 'AC_Inverter', 'connected', 'AC_Inverter', 'inverter'),
      device(4, 'PCS', 'disconnected', 'PCS', 'pcs'),
      device(5, 'PV_Group', 'connected', 'PV', 'pv'),
      device(6, 'Battery', 'connected', 'Battery', 'battery'),
      device(7, 'Single_Phase_Load', 'partial', 'Load', 'load'),
      device(8, 'Three_Phase_Hybrid_Inverter', 'connected', 'Hybrid_Inverter', 'hybrid'),
    ])

    expect(summary).toEqual({ connected: 5, disconnected: 1, partial: 2, total: 8 })
    expect(groups.map((g) => g.id)).toEqual(['Inverter', 'ESS', 'Generator', 'Meter', 'Load'])
    expect(groups.map((g) => g.label)).toEqual(groups.map((g) => g.id))
    expect(groups[0]!.devices.map((d) => d.instance_id)).toEqual([3, 8])
    expect(groups[0]!.kinds).toEqual(['inverter', 'hybrid'])
    expect(groups[1]).toMatchObject({
      connected: 1,
      hasDisconnected: true,
      kinds: ['pcs', 'battery'],
    })
    expect(groups[2]!.devices.map((d) => d.instance_id)).toEqual([2, 5])
  })

  it('never lets a hybrid inverter become its own row', () => {
    const groups = groupHomeDevices([
      device(1, 'AC_Inverter', 'connected', 'AC_Inverter', 'inverter'),
      device(2, 'Hybrid_Inverter', 'connected', 'Hybrid_Inverter', 'hybrid'),
      device(3, 'PCS', 'connected', 'PCS', 'pcs'),
      device(4, 'Battery', 'connected', 'Battery', 'battery'),
    ]).groups
    expect(groups.map((g) => g.label)).toEqual(['Inverter', 'ESS'])
  })

  it('omits empty categories and handles no devices', () => {
    expect(groupHomeDevices([])).toEqual({
      summary: { connected: 0, disconnected: 0, partial: 0, total: 0 },
      groups: [],
    })
    expect(groupHomeDevices([device(1, 'Mystery', 'partial')]).groups.map((g) => g.id)).toEqual([
      'Other',
    ])
  })
})

describe('visibleHomeDevices', () => {
  it('keeps every device when they fit', () => {
    const devices = [device(1, 'PV_Group', 'connected'), device(2, 'PV_Group', 'partial')]
    expect(visibleHomeDevices(devices, 9)).toEqual({ shown: devices, hidden: 0 })
  })

  it('folds the overflow and keeps faults visible first', () => {
    const devices = Array.from({ length: 20 }, (_, i) =>
      device(i + 1, 'PV_Group', i === 17 ? 'disconnected' : i === 12 ? 'partial' : 'connected'),
    )
    const { shown, hidden } = visibleHomeDevices(devices, 9)
    expect(shown).toHaveLength(8)
    expect(hidden).toBe(12)
    expect(shown.map((d) => d.instance_id)).toEqual([18, 13, 1, 2, 3, 4, 5, 6])
  })
})

describe('sampleConnectionState', () => {
  it('produces a stable mix of states', () => {
    const statuses = Array.from({ length: 9 }, (_, i) => sampleConnectionState(i).status)
    expect(statuses.filter((s) => s === 'disconnected')).toHaveLength(1)
    expect(statuses.filter((s) => s === 'partial')).toHaveLength(1)
    expect(sampleConnectionState(3)).toEqual(sampleConnectionState(3))
  })
})
