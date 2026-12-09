import type { ObjectDirective } from 'vue'

const observers = new WeakMap<HTMLElement, ResizeObserver>()

export const tableOverflowDirective: ObjectDirective<HTMLElement> = {
  mounted(table) {
    const wrap = table.querySelector<HTMLElement>(
      ':scope > .el-table__inner-wrapper > .el-table__body-wrapper > .el-scrollbar > .el-scrollbar__wrap',
    )
    const content = wrap?.firstElementChild
    if (!wrap || !content || typeof ResizeObserver === 'undefined') return

    const measure = () => {
      // Ignore fractional layout rounding at the bottom of a table that already fits.
      table.dataset.tableOverflowY = String(
        content.getBoundingClientRect().height > wrap.getBoundingClientRect().height + 1,
      )
    }
    const observer = new ResizeObserver(measure)
    observer.observe(wrap)
    observer.observe(content)
    observers.set(table, observer)
    measure()
  },
  beforeUnmount(table) {
    observers.get(table)?.disconnect()
    observers.delete(table)
  },
}
