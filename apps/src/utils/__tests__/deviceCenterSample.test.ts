import { describe, expect, it } from 'vitest'
import { buildDeviceSample, sampleHistory } from '../deviceCenterSample'
import { formatSampleClock, metricFor, normalizeUnit } from '../deviceCenter'
import type { DeviceInstance, DeviceProduct } from '@/types/deviceCenter'

const NOW = new Date(2026, 10, 16, 13, 48, 54).getTime()

const products: Record<string, DeviceProduct> = {
  battery: {
    product_name: 'battery',
    measurements: [
      { measurement_id: 1, name: 'SOC', unit: '%' },
      { measurement_id: 2, name: 'Power', unit: 'kw' },
    ],
  },
}

const devices: DeviceInstance[] = Array.from({ length: 7 }, (_, i) => ({
  instance_id: i + 1,
  instance_name: `battery_${i + 1}`,
  product_name: 'battery',
}))

describe('buildDeviceSample', () => {
  it('mixes connection states and ages disconnected readings', () => {
    const { snapshots, pointStates } = buildDeviceSample(devices, products, NOW)

    expect(pointStates[1]).toEqual([true])
    expect(pointStates[4]).toEqual([false])
    expect(pointStates[6]).toEqual([true, false])
    expect(snapshots[6]).toBeDefined()
    expect(snapshots[1].timestamps['1']).toBe(NOW - 2000)
    expect(NOW - Number(snapshots[4].timestamps['1'])).toBeGreaterThan(60_000)
  })

  it('is stable between renders and keeps values in plausible ranges', () => {
    const first = buildDeviceSample(devices, products, NOW)
    const second = buildDeviceSample(devices, products, NOW)
    expect(second.snapshots).toEqual(first.snapshots)
    const soc = Number(first.snapshots[1].values['1'])
    expect(soc).toBeGreaterThanOrEqual(45)
    expect(soc).toBeLessThanOrEqual(92)
  })
})

describe('normalizeUnit', () => {
  it('uses SI spelling and keeps unknown units', () => {
    expect(normalizeUnit('kw')).toBe('kW')
    expect(normalizeUnit('KWH')).toBe('kWh')
    expect(normalizeUnit(' hz ')).toBe('Hz')
    expect(normalizeUnit('°C')).toBe('°C')
    expect(normalizeUnit(null)).toBe('')
  })
})

describe('state point labels', () => {
  const read = (name: string, value: unknown) =>
    metricFor(
      { measurement_id: 1, name, unit: '' },
      { values: { '1': value }, timestamps: { '1': NOW } },
      NOW,
    )

  it('translates unambiguous state codes and leaves the rest numeric', () => {
    expect(read('Start Stop Status', 1)).toMatchObject({ value: 'Running', tone: 'success' })
    expect(read('Grid Status', '0')).toMatchObject({ value: 'Off-grid', tone: 'warning' })
    expect(read('Direction', 1)).toMatchObject({ value: 'Discharging', tone: 'warning' })
    expect(read('Operating Mode', 1)).toMatchObject({ value: '1' })
    expect(read('Operating Mode', 1).tone).toBeUndefined()
    expect(read('Start Stop Status', 7).value).toBe('7')
  })
})

describe('sampleHistory', () => {
  const metric = (name: string, value: string, unit: string, timestamp = NOW) => ({
    id: 3,
    name,
    value,
    unit,
    timestamp,
    available: true,
    quality: 'fresh' as const,
  })
  const DAY = 24 * 3_600_000

  it('resets daily energy at midnight and ends at the current value', () => {
    const samples = sampleHistory(metric('Energy Today', '262.9', 'kWh'), NOW - DAY, NOW)
    const today = samples.filter(
      (s) => new Date(s.timestamp!).getDate() === new Date(NOW).getDate(),
    )
    const values = today.map((s) => s.value as number)
    expect(values[0]).toBe(0)
    expect(values.every((v, i) => i === 0 || v >= values[i - 1])).toBe(true)
    expect(values.at(-1)).toBeCloseTo(262.9, 0)
  })

  it('grows lifetime energy only slightly within a day', () => {
    const values = sampleHistory(metric('Energy Total', '618.1', 'kWh'), NOW - DAY, NOW).map(
      (s) => s.value as number,
    )
    expect(values[0]).toBeGreaterThan(600)
    expect(values.at(-1)).toBeCloseTo(618.1, 1)
  })

  it('keeps PV power at zero overnight', () => {
    const samples = sampleHistory(metric('PV Power', '11.7', 'kW'), NOW - DAY, NOW)
    const night = samples.filter((s) => new Date(s.timestamp!).getHours() < 5)
    expect(night.length).toBeGreaterThan(0)
    expect(night.every((s) => s.value === 0)).toBe(true)
  })

  it('stops the line at the last sample of a stale metric', () => {
    const samples = sampleHistory(
      metric('DC Power', '37.5', 'kW', NOW - 3 * 3_600_000),
      NOW - DAY,
      NOW,
    )
    expect(samples.at(-1)!.value).toBeNull()
    expect(samples[0].value).not.toBeNull()
  })

  it('has no history for text readings', () => {
    expect(sampleHistory(metric('Start Stop Status', 'Running', ''), NOW - DAY, NOW)).toEqual([])
  })
})

describe('formatSampleClock', () => {
  it('shortens today and keeps the year only when it differs', () => {
    expect(formatSampleClock(NOW - 1000, NOW)).toBe('13:48:53')
    expect(formatSampleClock(new Date(2026, 9, 22, 8, 40).getTime(), NOW)).toBe('10/22 08:40')
    expect(formatSampleClock(new Date(2025, 9, 22, 8, 40).getTime(), NOW)).toBe('2025/10/22 08:40')
  })
})
