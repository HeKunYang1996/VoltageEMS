import { describe, it, expect } from 'vitest'
import {
  buildComparisonPoints,
  comparisonMeasurement,
  comparisonGroup,
} from '../statisticsComparison'
import battery from '../../../../libs/voltage-model/src/products/Battery.json'
import meter from '../../../../libs/voltage-model/src/products/Meter.json'

describe('product-defined history comparisons', () => {
  it('normalizes compatible units without merging different physical quantities', () => {
    expect(comparisonMeasurement({ name: 'Voltage', unit: 'kV' })).toEqual({
      group: 'voltage',
      unit: 'V',
      factor: 1000,
    })
    expect(comparisonMeasurement({ name: 'Power', unit: 'W' })).toEqual({
      group: 'power',
      unit: 'kW',
      factor: 0.001,
    })
    expect(comparisonMeasurement({ name: 'Temperature', unit: '℃' })?.unit).toBe('°C')
    expect(comparisonMeasurement({ name: 'SOC', unit: '%' })?.group).toBe('soc')
    expect(comparisonMeasurement({ name: 'SOH', unit: '%' })?.group).toBe('soh')
    expect(comparisonMeasurement({ name: 'Power Factor', unit: null })?.group).toBe('factor')
    expect(comparisonMeasurement({ name: 'Reactive Power', unit: 'kvar' })?.group).toBe('reactive')
    expect(comparisonMeasurement({ name: 'PV Voltage (Array)', unit: 'V' })?.group).toBe('voltage')
    expect(comparisonMeasurement({ name: 'PV Power (Array)', unit: 'kw' })?.group).toBe('power')
    expect(comparisonMeasurement({ name: 'Apparent Power', unit: 'kVA' })?.group).toBe('apparent')
  })
  it('uses the actual product measurements and excludes arrays, status and display placeholders', () => {
    const points = buildComparisonPoints(
      [
        { instance_id: 2, instance_name: 'Battery A', product_name: 'Battery' },
        { instance_id: 8, instance_name: 'Meter A', product_name: 'Meter' },
      ],
      {
        Battery: {
          product_name: 'Battery',
          measurements: battery.M.map((m) => ({
            measurement_id: m.id,
            name: m.name,
            unit: m.unit,
          })),
        },
        Meter: {
          product_name: 'Meter',
          measurements: meter.M.map((m) => ({ measurement_id: m.id, name: m.name, unit: m.unit })),
        },
      },
    )
    expect(points.filter((point) => comparisonGroup(point) === 'voltage').length).toBeGreaterThan(4)
    expect(points.some((point) => point.name === 'Power Factor')).toBe(true)
    expect(points.some((point) => point.name === 'Cell Voltage Array')).toBe(false)
    expect(points.some((point) => point.name === 'Charge Discharge Status')).toBe(false)
    expect(points.some((point) => point.name === 'Battery System')).toBe(false)
    expect(points.find((point) => point.name === 'SOC')?.id).toBe('2:7')
  })
})
