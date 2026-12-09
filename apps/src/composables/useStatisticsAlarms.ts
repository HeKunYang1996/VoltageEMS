import { computed, onScopeDispose, ref, shallowRef, watch, type Ref } from 'vue'
import { Request } from '@/utils/request'
import { createStatisticsSampleAlarms } from '@/utils/statisticsSample'
import type { StatisticsRange } from '@/utils/productionStatistics'
import { summarizeStatisticsAlarms, type StatisticsAlarmRecord } from '@/utils/statisticsAlarms'

export function useStatisticsAlarms(range: Ref<StatisticsRange | null>, sampleMode?: Ref<boolean>) {
  const loading = ref(false),
    error = ref(false),
    incomplete = ref(false)
  const result = shallowRef<ReturnType<typeof summarizeStatisticsAlarms> | null>(null)
  let version = 0,
    disposed = false
  let controller: AbortController | undefined
  async function readAll(path: string, params: Record<string, number>, signal: AbortSignal) {
    const records = new Map<number, StatisticsAlarmRecord>()
    let expected = 0
    for (let page = 1; page <= 50; page++) {
      const response = await Request.get<{ list: StatisticsAlarmRecord[]; total: number }>(
        path,
        { ...params, page, page_size: 200 },
        { signal, skipGlobalLoading: true, showErrorMessage: false },
      )
      if (
        !response.success ||
        !Array.isArray(response.data?.list) ||
        !Number.isInteger(response.data.total) ||
        response.data.total < 0
      )
        throw new Error('Alarms unavailable')
      expected = response.data.total
      response.data.list.forEach((row) => records.set(row.id, row))
      if (page * 200 >= expected)
        return { rows: [...records.values()], complete: records.size === expected }
      if (!response.data.list.length) break
    }
    return { rows: [...records.values()], complete: false }
  }
  async function refresh() {
    const current = ++version
    controller?.abort()
    controller = new AbortController()
    const signal = controller.signal
    result.value = null
    error.value = false
    incomplete.value = false
    loading.value = false
    const window = range.value,
      now = Date.now()
    if (window && sampleMode?.value) {
      const sample = createStatisticsSampleAlarms(window)
      result.value = summarizeStatisticsAlarms(sample.active, sample.events, window, window.end)
      return
    }
    if (!window || window.start >= now || disposed) return
    loading.value = true
    try {
      const [active, events] = await Promise.all([
        readAll('/alarmApi/alerts', {}, signal),
        readAll(
          '/alarmApi/alert-events',
          {
            start_time: Math.floor(window.start / 1000),
            end_time: Math.ceil(Math.min(window.end, now) / 1000) - 1,
          },
          signal,
        ),
      ])
      if (disposed || current !== version) return
      if (!active.complete || !events.complete) {
        incomplete.value = true
        return
      }
      result.value = summarizeStatisticsAlarms(active.rows, events.rows, window, now)
    } catch {
      if (!disposed && current === version && !signal.aborted) error.value = true
    } finally {
      if (!disposed && current === version) loading.value = false
    }
  }
  watch(
    [range, () => sampleMode?.value],
    () => {
      void refresh()
    },
    { immediate: true },
  )
  onScopeDispose(() => {
    disposed = true
    version++
    controller?.abort()
  })
  return {
    loading,
    error,
    incomplete,
    result,
    refresh,
    empty: computed(() => result.value?.total === 0),
  }
}
