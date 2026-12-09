import { describe, expect, it } from 'vitest'
import {
  buildEnumIndex,
  findDuplicateEnumValues,
  formatEnumReading,
  getDisplayGroup,
  isDefaultDisplay,
  isEnumOptionConfigured,
  isEnumPoint,
  isMonitorVisible,
} from '@/utils/pointEnum'

const runState = {
  type: 'enum',
  enumData: [
    { key: '1', label: 'Stopped', value: '11' },
    { key: '2', label: 'Running', value: '22' },
  ],
}

describe('pointEnum', () => {
  it('识别 enum 类型点位', () => {
    expect(isEnumPoint(runState)).toBe(true)
    expect(isEnumPoint({ type: 'ENUM', enumData: [] })).toBe(true)
    expect(isEnumPoint({ type: 'float' })).toBe(false)
    expect(isEnumPoint(undefined)).toBe(false)
  })

  it('按字符串 key 建索引，数字或字符串读数都能取到标签', () => {
    const index = buildEnumIndex(runState)
    expect(index.get('2')?.label).toBe('Running')
    expect(formatEnumReading(runState, 2, index)).toBe('Running')
    expect(formatEnumReading(runState, '1')).toBe('Stopped')
  })

  it('null、空值和未匹配的读数显示占位符', () => {
    expect(formatEnumReading(runState, null)).toBe('—')
    expect(formatEnumReading(runState, undefined)).toBe('—')
    expect(formatEnumReading(runState, '')).toBe('—')
    expect(formatEnumReading(runState, 9)).toBe('—')
  })

  it('HTTP /data 的设备原值不会被误当成枚举 key', () => {
    expect(formatEnumReading(runState, '22')).toBe('—')
  })

  it('monitorVisible / isDisplay 为字符串标志', () => {
    expect(isMonitorVisible({ monitorVisible: 'false' })).toBe(false)
    expect(isMonitorVisible({ monitorVisible: 'true' })).toBe(true)
    expect(isMonitorVisible(undefined)).toBe(true)
    expect(isDefaultDisplay({ isDisplay: 'true' })).toBe(true)
    expect(isDefaultDisplay({ isDisplay: 'false' })).toBe(false)
    expect(isDefaultDisplay({ isDisplay: true })).toBe(true)
    expect(isDefaultDisplay(null)).toBe(false)
    expect(getDisplayGroup({ displayGroup: ' DC ' })).toBe('DC')
  })

  it('检查已配置的实际值与重复值', () => {
    expect(isEnumOptionConfigured({ key: '1', label: 'A', value: '' })).toBe(false)
    expect(isEnumOptionConfigured({ key: '1', label: 'A', value: '0' })).toBe(true)
    expect(
      findDuplicateEnumValues([{ value: '1' }, { value: ' 1' }, { value: '' }, { value: '' }]),
    ).toEqual(['1'])
  })
})
