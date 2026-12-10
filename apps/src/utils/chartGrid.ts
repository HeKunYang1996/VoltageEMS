import { pxToResponsive } from '@/utils/responsive'

/** 四个方向的 grid 边距，单位为设计稿 px */
export interface GridConfig {
  left?: number
  right?: number
  top?: number
  bottom?: number
}

export interface GridDimensions {
  left: number
  right: number
  top: number
  bottom: number
}

export interface GridDefaults {
  normal?: GridConfig
  fullScreen?: GridConfig
}

const NORMAL_FALLBACK: Required<GridConfig> = { left: 0, right: 0, top: 45, bottom: 10 }
const FULL_SCREEN_FALLBACK: Required<GridConfig> = { left: 50, right: 50, top: 90, bottom: 50 }

/**
 * 计算 ECharts grid 边距。
 *
 * 各图表组件的 grid 逻辑此前逐字重复，只有默认 top 值不同，
 * 这里统一为「调用方显式传入的 config → defaults → 内置兜底」三级取值。
 *
 * 注意：返回值依赖容器实际宽度（pxToResponsive），
 * 因此容器尺寸变化后必须重新调用并 setOption，仅 resize() 不足以更新边距比例。
 */
export function resolveGridConfig(
  isFullScreen: boolean,
  gridConfig: GridConfig | undefined,
  fullScreenGridConfig: GridConfig | undefined,
  defaults?: GridDefaults,
): GridDimensions {
  const source = (isFullScreen ? fullScreenGridConfig : gridConfig) ?? {}
  const fallback = isFullScreen ? FULL_SCREEN_FALLBACK : NORMAL_FALLBACK
  const override = (isFullScreen ? defaults?.fullScreen : defaults?.normal) ?? {}

  const pick = (key: keyof GridConfig): number => {
    const explicit = source[key]
    // 0 是合法值（如 left: 0），不能走 falsy 判断
    if (explicit !== undefined && explicit !== null) return explicit
    const fromDefaults = override[key]
    if (fromDefaults !== undefined && fromDefaults !== null) return fromDefaults
    return fallback[key]
  }

  return {
    left: pxToResponsive(pick('left')),
    right: pxToResponsive(pick('right')),
    top: pxToResponsive(pick('top')),
    bottom: pxToResponsive(pick('bottom')),
  }
}
