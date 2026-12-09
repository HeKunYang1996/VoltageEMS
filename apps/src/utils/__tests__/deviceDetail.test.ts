import { describe, expect, it } from 'vitest'
import { deviceDetailGroups, formatDeviceSample } from '../deviceDetail'
import { metricFor } from '../deviceCenter'

describe('device detail point groups', () => {
  it('keeps every product point exactly once without dropping zero or missing data', () => {
    const names = ['AC Voltage', 'PV Input Power', 'Battery SOC', 'Temperature', 'Operating Status']
    const metrics = names.map((name, index) =>
      metricFor(
        { measurement_id: index, name },
        {
          values: { '0': 0 },
          timestamps: { '0': Date.now() },
        },
        Date.now(),
      ),
    )
    const groups = deviceDetailGroups(metrics, 'hybrid')
    expect(groups.map((group) => group.title)).toEqual([
      'AC output',
      'PV input',
      'Battery',
      'Temperature',
      'Other measurements',
    ])
    expect(groups.flatMap((group) => group.metrics)).toEqual(metrics)
    expect(groups[0]?.metrics[0]?.value).toBe('0')
    expect(groups[1]?.metrics[0]?.value).toBe('—')
  })
  it('keeps meter readings together rather than splitting frequency from power and energy', () => {
    const metrics = ['Total Active Power', 'Energy Today', 'Frequency'].map((name, id) =>
      metricFor({ measurement_id: id, name }, undefined, Date.now()),
    )
    expect(deviceDetailGroups(metrics, 'meter')).toEqual([{ title: 'Measurements', metrics }])
  })
  it('does not create empty sections', () => {
    expect(deviceDetailGroups([])).toEqual([])
  })
  it('shows absent sampling time explicitly', () => {
    expect(formatDeviceSample(null)).toBe('Unavailable')
    expect(formatDeviceSample(0)).toBe('Unavailable')
  })
})
