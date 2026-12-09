/** Escape labels only when interpolating text into ECharts HTML tooltips. */
export function chartText(value: unknown): string {
  return String(value ?? '').replace(
    /[&<>"']/g,
    (character) =>
      ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[character]!,
  )
}

/** Display precision only; retain original readings for calculation. */
export function chartNumber(value: unknown): string {
  if (value === null || value === undefined || value === '') return '--'
  if (typeof value !== 'number' && typeof value !== 'string') return '--'
  const number = Number(value)
  return Number.isFinite(number)
    ? number.toLocaleString('en-US', { maximumFractionDigits: 2 })
    : '--'
}
