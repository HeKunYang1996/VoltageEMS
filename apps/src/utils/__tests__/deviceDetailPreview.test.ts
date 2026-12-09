import { readFileSync } from 'node:fs'
import { resolve, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import {
  hybridPreviewMetrics,
  hybridPreviewProperties,
  hybridPreviewPvGroups,
} from '../deviceDetailPreview'
import { normalizeUnit } from '../deviceCenter'

const product = (name: string) =>
  JSON.parse(
    readFileSync(
      resolve(
        dirname(fileURLToPath(import.meta.url)),
        '../../../../libs/voltage-model/src/products',
        `${name}.json`,
      ),
      'utf8',
    ),
  ) as {
    M: Array<{ id: number; name: string; unit?: string; type?: string; options?: string[] }>
    P: Array<{ id: number; name: string; unit?: string }>
  }

describe('hybrid detail preview follows the actual product model', () => {
  it('uses the complete hybrid measurement definition without invented points', () => {
    expect(hybridPreviewMetrics.map(({ id, name, unit }) => ({ id, name, unit }))).toEqual(
      product('Hybrid_Inverter').M.map(({ id, name, unit }) => ({ id, name, unit: unit ?? '' })),
    )
  })
  it('uses model-defined enum values rather than invented numeric status codes', () => {
    const point = product('Hybrid_Inverter').M.find((point) => point.id === 27)!
    expect(point.options).toContain(hybridPreviewMetrics.find((metric) => metric.id === 27)?.value)
  })
  it('uses actual property IDs, names and units for rated information', () => {
    expect(
      hybridPreviewProperties.map(({ property_id, name, unit }) => ({
        id: property_id,
        name,
        unit,
      })),
    ).toEqual(
      product('Hybrid_Inverter').P.map(({ id, name, unit }) => ({ id, name, unit: unit ?? '' })),
    )
  })
  it('uses PV group point IDs from the PV product rather than inverter IDs', () => {
    const pv = product('PV_Group')
    for (const group of hybridPreviewPvGroups) {
      for (const metric of group.metrics) {
        const point = pv.M.find((point) => point.id === metric.id)
        expect(point?.name).toBe(metric.name)
        expect(normalizeUnit(point?.unit)).toBe(metric.unit)
      }
    }
  })
})
