import type { PointEnumOption, PointMeasurementAttr } from '@/types/deviceConfiguration'

export const ENUM_POINT_TYPE = 'enum'
export const ENUM_EMPTY_LABEL = '—'

interface EnumPointLike {
  type?: string | null
  enumData?: PointEnumOption[] | null
}

/** 点位定义声明为 enum 才按枚举处理，enumData 为空数组也视为枚举点。 */
export function isEnumPoint(point: EnumPointLike | null | undefined): boolean {
  return String(point?.type ?? '').toLowerCase() === ENUM_POINT_TYPE
}

export function buildEnumIndex(
  point: EnumPointLike | null | undefined,
): Map<string, PointEnumOption> {
  return new Map((point?.enumData ?? []).map((option) => [String(option.key), option]))
}

/**
 * WebSocket inst M 推送的是枚举 key（数字）；HTTP /data 返回的设备原值不能传入此函数。
 * reading 为 null、未匹配或索引为空时返回占位符。
 */
export function formatEnumReading(
  point: EnumPointLike | null | undefined,
  reading: unknown,
  index: Map<string, PointEnumOption> = buildEnumIndex(point),
): string {
  if (reading === null || reading === undefined || reading === '') return ENUM_EMPTY_LABEL
  return index.get(String(reading))?.label ?? ENUM_EMPTY_LABEL
}

/** 枚举选项已配置设备实际值才能下发。 */
export function isEnumOptionConfigured(option: PointEnumOption): boolean {
  return String(option.value ?? '').trim() !== ''
}

/** monitorVisible 是字符串标志，仅 "false" 隐藏。 */
export function isMonitorVisible(attr: PointMeasurementAttr | null | undefined): boolean {
  return (
    String(attr?.monitorVisible ?? '')
      .trim()
      .toLowerCase() !== 'false'
  )
}

/** isDisplay 是字符串标志，仅 "true" 表示默认重点展示；兼容历史布尔值。 */
export function isDefaultDisplay(attr: PointMeasurementAttr | null | undefined): boolean {
  return (
    String(attr?.isDisplay ?? '')
      .trim()
      .toLowerCase() === 'true'
  )
}

export function getDisplayGroup(attr: PointMeasurementAttr | null | undefined): string {
  return String(attr?.displayGroup ?? '').trim()
}

/** M 点不同选项的设备实际值不能重复，返回重复的值列表。 */
export function findDuplicateEnumValues(options: Array<Pick<PointEnumOption, 'value'>>): string[] {
  const seen = new Set<string>()
  const duplicates = new Set<string>()
  options.forEach(({ value }) => {
    const normalized = String(value ?? '').trim()
    if (!normalized) return
    if (seen.has(normalized)) duplicates.add(normalized)
    seen.add(normalized)
  })
  return [...duplicates]
}
