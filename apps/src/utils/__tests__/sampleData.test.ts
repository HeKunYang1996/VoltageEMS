import { describe, expect, it } from 'vitest'
import { isSampleDataEnabled } from '@/utils/sampleData'

describe('isSampleDataEnabled', () => {
  it('is on in development and opt-in for production builds', () => {
    expect(isSampleDataEnabled({ DEV: true, VITE_SAMPLE_DATA: undefined })).toBe(true)
    expect(isSampleDataEnabled({ DEV: false, VITE_SAMPLE_DATA: 'true' })).toBe(true)
    expect(isSampleDataEnabled({ DEV: false, VITE_SAMPLE_DATA: 'false' })).toBe(false)
    expect(isSampleDataEnabled({ DEV: false, VITE_SAMPLE_DATA: undefined })).toBe(false)
  })
})
