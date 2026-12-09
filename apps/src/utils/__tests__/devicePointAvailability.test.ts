import { describe, expect, it } from 'vitest'
import { connectionState, devicePointAvailability, DATA_STALE_AFTER_MS } from '../deviceCenter'
import type { InstancePointList } from '@/types/deviceConfiguration'
import type { DeviceSnapshot } from '@/types/deviceCenter'
const now = Date.parse('2026-12-09T08:00:00Z')
const routing = { enabled: true, channel_id: 1, channel_point_id: 0, channel_type: 'T' as const }
const points = (): InstancePointList => ({
  measurements: [
    {
      measurement_id: 1,
      name: 'Hidden M',
      unit: null,
      attr: { monitorVisible: 'false' },
      routing: { ...routing },
    },
  ],
  actions: [{ action_id: 1, name: 'A', unit: null, routing: { ...routing, channel_type: 'A' } }],
  properties: [],
})
const sample = (value: unknown = 0, ts: unknown = now): DeviceSnapshot => ({
  values: { '1': value },
  timestamps: { '1': ts },
})
const state = (
  p = points(),
  m: DeviceSnapshot | undefined = sample(),
  a: DeviceSnapshot | undefined = sample(),
  receiving = true,
) => connectionState(devicePointAvailability(p, m, a, now, receiving)).status

describe('M/A data connection completeness', () => {
  it('includes hidden measurements and actions with the same ID independently, and accepts zero', () => {
    expect(state()).toBe('connected')
    expect(state(points(), sample(0), sample(false))).toBe('connected')
    expect(state(points(), sample(), { values: {}, timestamps: {} })).toBe('partial')
  })
  it('counts unbound or disabled points as unavailable; all unbound is disconnected', () => {
    const p = points()
    delete p.actions[0].routing
    expect(state(p)).toBe('partial')
    p.measurements[0].routing!.enabled = false
    expect(state(p)).toBe('disconnected')
    expect(state({ measurements: [], actions: [], properties: [] })).toBe('disconnected')
    expect(
      connectionState(devicePointAvailability(undefined, sample(), sample(), now, true)).status,
    ).toBe('disconnected')
  })
  it('requires valid values and source timestamps, not socket receipt times or defaults', () => {
    for (const [value, ts] of [
      [null, now],
      ['', now],
      [NaN, now],
      [0, 0],
      [0, null],
      [0, now + 60_000],
      [0, now - DATA_STALE_AFTER_MS - 1],
    ]) {
      expect(state(points(), sample(value, ts), sample())).toBe('partial')
      expect(state(points(), sample(value, ts), sample(value, ts))).toBe('disconnected')
    }
    expect(state(points(), sample('0', now / 1000), sample(0, now * 1000))).toBe('connected')
  })
  it('counts all points, not just visible overview metrics, and refuses malformed routes', () => {
    for (const route of [
      undefined,
      { ...routing, channel_id: null },
      { ...routing, channel_point_id: null },
    ]) {
      const p = points()
      p.measurements[0].routing = route
      expect(state(p)).toBe('partial')
    }
    expect(state(points(), sample(), sample(), false)).toBe('disconnected')
  })
})
