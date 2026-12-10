import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import {
  fetchForecastAccuracy,
  fetchForecastLoad,
  fetchForecastPV,
  fetchForecastSummary,
} from '@/api/forecast'
import type {
  AccuracyResponse,
  ForecastSummary,
  TimeSeriesPoint,
  TimeSeriesResponse,
} from '@/types/forecast'
import { forecastWindow, type ForecastChartPoint, type ForecastWindow } from '@/utils/forecast'

/** Two forecast targets share one collection policy and one refresh timer. */
export type ForecastTarget = 'pv' | 'load'

export interface ForecastTargetState {
  points: TimeSeriesPoint[]
  window: ForecastWindow | null
  message: string | null
}

export interface ForecastDashboardData {
  summary: ForecastSummary | null
  accuracy: AccuracyResponse | null
  targets: Record<ForecastTarget, ForecastTargetState>
}

const REFRESH_MS = 15 * 60 * 1000

function emptyTarget(): ForecastTargetState {
  return { points: [], window: null, message: null }
}

function toState(response: TimeSeriesResponse): ForecastTargetState {
  const points = Array.isArray(response.data) ? response.data : []
  return { points, window: forecastWindow(points), message: response.message ?? null }
}

/**
 * Forecast dashboard data from forecastsrv.
 * Every field shown in the UI is derived from these three responses; nothing is
 * generated locally when a request fails — the failure is surfaced instead.
 */
export function useForecastData() {
  const summary = shallowRef<ForecastSummary | null>(null)
  const accuracy = shallowRef<AccuracyResponse | null>(null)
  const pv = ref<ForecastTargetState>(emptyTarget())
  const load = ref<ForecastTargetState>(emptyTarget())
  const loading = ref(true)
  const error = ref('')
  const refreshedAt = ref<number | null>(null)
  /** Browser zone: the API returns absolute ISO timestamps and no site zone. */
  const timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone

  let disposed = false
  let inFlight: AbortController | null = null

  async function refresh() {
    if (inFlight) return
    const controller = new AbortController()
    inFlight = controller
    loading.value = true
    error.value = ''
    try {
      const [summaryRes, accuracyRes, pvRes, loadRes] = await Promise.allSettled([
        fetchForecastSummary(),
        fetchForecastAccuracy(),
        fetchForecastPV(),
        fetchForecastLoad(),
      ])
      if (disposed) return
      if (summaryRes.status === 'fulfilled') summary.value = summaryRes.value
      if (accuracyRes.status === 'fulfilled') accuracy.value = accuracyRes.value
      pv.value = pvRes.status === 'fulfilled' ? toState(pvRes.value) : emptyTarget()
      load.value = loadRes.status === 'fulfilled' ? toState(loadRes.value) : emptyTarget()
      const failures = [summaryRes, accuracyRes, pvRes, loadRes].filter(
        (result) => result.status === 'rejected',
      ).length
      if (failures === 4) error.value = 'Forecast service is unavailable.'
      else if (failures) error.value = 'Some forecast data is unavailable.'
      else refreshedAt.value = Date.now()
    } catch {
      if (!disposed) error.value = 'Forecast service is unavailable.'
    } finally {
      if (!disposed) loading.value = false
      inFlight = null
    }
  }

  /** Chart input: one series per target, forecast and actual on the same timeline. */
  const chartPoints = computed<Record<ForecastTarget, ForecastChartPoint[]>>(() => ({
    pv: pv.value.points.map((point) => ({
      ts: point.ts,
      predictedKw: point.predicted,
      actualKw: point.actual,
    })),
    load: load.value.points.map((point) => ({
      ts: point.ts,
      predictedKw: point.predicted,
      actualKw: point.actual,
    })),
  }))

  let timer: ReturnType<typeof setInterval> | undefined
  onMounted(() => {
    void refresh()
    timer = setInterval(refresh, REFRESH_MS)
  })
  onUnmounted(() => {
    disposed = true
    if (timer) clearInterval(timer)
  })

  return {
    summary,
    accuracy,
    pv,
    load,
    chartPoints,
    window: computed<ForecastWindow | null>(() => pv.value.window ?? load.value.window),
    loading,
    error,
    refreshedAt,
    timeZone,
    refresh,
  }
}
