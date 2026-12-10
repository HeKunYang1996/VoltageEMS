/**
 * CSS 变量读取工具。
 *
 * ECharts / Canvas 等配置只接受真实色值，无法直接使用 `var(--vt-*)`。
 * 此模块把 tokens.css 中的变量解析成具体色值，供图表等 JS 配置使用。
 *
 * 使用方式：
 *   import { cssVar, cssVars, chartTheme } from '@/utils/cssVar'
 *   backgroundColor: cssVar('--vt-chart-tooltip-bg')
 */

type CssVarTarget = HTMLElement | null | undefined

let probe: HTMLElement | null = null

/** 惰性创建一个挂载在 body 下的探针元素，用于解析变量值。 */
function getProbe(): HTMLElement | null {
  if (typeof document === 'undefined') return null
  if (probe?.isConnected) return probe
  probe = document.createElement('div')
  probe.style.cssText = 'position:absolute;visibility:hidden;pointer-events:none;height:0;width:0;'
  document.body.appendChild(probe)
  return probe
}

/** 读取单个 CSS 变量，未定义时返回 fallback。 */
export function cssVar(name: string, fallback = '', target?: CssVarTarget): string {
  const el = target ?? getProbe()
  if (!el || typeof window === 'undefined') return fallback
  const value = window.getComputedStyle(el).getPropertyValue(name).trim()
  return value || fallback
}

/** 批量读取，返回与入参同键的对象。 */
export function cssVars<T extends Record<string, string>>(map: T, target?: CssVarTarget): Record<keyof T, string> {
  const result = {} as Record<keyof T, string>
  for (const key of Object.keys(map) as Array<keyof T>) {
    result[key] = cssVar(map[key], map[key], target)
  }
  return result
}

/** 图表公共配色，对应 tokens.css 的 --vt-chart-* 与 --vt-color-chart-*。 */
export function chartTheme(target?: CssVarTarget) {
  return {
    tooltipBg: cssVar('--vt-chart-tooltip-bg', '#3f4f75', target),
    tooltipText: cssVar('--vt-chart-tooltip-text', '#ffffff', target),
    axisLabel: cssVar('--vt-chart-axis-label', '#7a8092', target),
    splitLine: cssVar('--vt-chart-split-line', 'rgba(148, 166, 197, 0.2)', target),
    axisLine: cssVar('--vt-chart-axis-line', 'rgba(148, 166, 197, 0.3)', target),
    gridFill: cssVar('--vt-chart-grid-fill', 'rgba(79, 173, 247, 0.08)', target),
    pv: cssVar('--vt-color-chart-pv', '#69cbff', target),
    ess: cssVar('--vt-color-chart-ess', '#4fadf7', target),
    dg: cssVar('--vt-color-chart-dg', '#f6c85f', target),
    online: cssVar('--vt-color-chart-online', '#6dd400', target),
    alarm: cssVar('--vt-color-chart-alarm', '#ff4d4f', target),
    /** 图表文字层级：title/legend 用 primary，普通标签用 secondary，辅助说明用 tertiary */
    textPrimary: cssVar('--vt-text-inverse', '#ffffff', target),
    textSecondary: cssVar('--vt-chart-text-secondary', 'rgba(255, 255, 255, 0.6)', target),
    textMuted: cssVar('--vt-chart-text-muted', 'rgba(255, 255, 255, 0.85)', target),
    textFaint: cssVar('--vt-chart-text-faint', 'rgba(255, 255, 255, 0.12)', target),
    /** 阴影与遮罩 */
    shadow: cssVar('--vt-chart-shadow', 'rgba(0, 0, 0, 0.15)', target),
    shadowSoft: cssVar('--vt-chart-shadow-soft', 'rgba(0, 0, 0, 0.12)', target),
    /** 图表容器底色 */
    surface: cssVar('--vt-bg-page', '#212c49', target),
  }
}
