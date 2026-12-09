import { ref } from 'vue'
import { Request, type ApiResponse } from '@/utils/request'
import type { HistoryAlarmData } from '@/types/alarm'
import type { TableDataResponse } from './useTableData'
import { createStatisticsSampleAlarms } from '@/utils/statisticsSample'
import {
  alarmEpisodeKey,
  summarizeStatisticsAlarms,
  type StatisticsAlarmRecord,
} from '@/utils/statisticsAlarms'
import { downloadCsv } from '@/utils/csv'
import { statisticsTooltipTime } from '@/utils/productionStatistics'

type Params = Record<string, any>
type AlarmRow = StatisticsAlarmRecord & Partial<Omit<HistoryAlarmData, keyof StatisticsAlarmRecord>>

/** Read every page before applying an exact instance filter; never filter only one server page. */
export async function readCompleteAlarms(path: string, params: Params): Promise<AlarmRow[]> {
  const records = new Map<number, AlarmRow>()
  for (let page = 1; page <= 50; page++) {
    const response = await Request.get<{ list: AlarmRow[]; total: number }>(
      path,
      { ...params, page, page_size: 200 },
      { skipGlobalLoading: true, showErrorMessage: false },
    )
    const data = response.data
    if (
      !response.success ||
      !Array.isArray(data?.list) ||
      !Number.isInteger(data.total) ||
      data.total < 0
    )
      throw new Error('Unable to load alarm records. Please retry.')
    data.list.forEach((row) => records.set(row.id, row))
    if (page * 200 >= data.total) {
      if (records.size !== data.total) break
      return [...records.values()]
    }
    if (!data.list.length) break
  }
  throw new Error(
    'Too many or changing alarm records. Please select a shorter time range and retry.',
  )
}

export function useAlarmHistorySource(sampleMode: () => boolean) {
  const error = ref('')
  let version = 0
  async function scopedRows(params: Params): Promise<HistoryAlarmData[]> {
    const start = Number(params.start_time) * 1000
    const end = (Number(params.end_time) + 1) * 1000
    if (
      sampleMode() &&
      (!Number.isFinite(start) ||
        !Number.isFinite(end) ||
        start >= end ||
        end - start > 93 * 86400000)
    )
      throw new Error('Select a valid time range of up to 93 days.')
    const range = {
      start: Number.isFinite(start) ? start : 0,
      end: Number.isFinite(end) ? end : Date.now(),
      startDate: '',
      endDate: '',
    }
    let active: AlarmRow[], events: AlarmRow[]
    if (sampleMode()) ({ active, events } = createStatisticsSampleAlarms(range))
    else {
      const common = params.warning_level ? { warning_level: params.warning_level } : {}
      ;[active, events] = await Promise.all([
        readCompleteAlarms('/alarmApi/alerts', {
          ...common,
          service_type: 'inst',
          channel_id: params.channel_id,
        }),
        readCompleteAlarms('/alarmApi/alert-events', {
          ...common,
          service_type: 'inst',
          ...(params.start_time != null ? { start_time: params.start_time } : {}),
          ...(params.end_time != null ? { end_time: params.end_time } : {}),
        }),
      ])
    }
    const originalKey = (row: StatisticsAlarmRecord) =>
      `${alarmEpisodeKey(row)}:${row.id}:${row.recovered_at ?? ''}`
    const originals = new Map([...events, ...active].map((row) => [originalKey(row), row]))
    return summarizeStatisticsAlarms(active, events, range, sampleMode() ? end : Date.now())
      .rows.filter(
        (row) =>
          (!params.channel_id ||
            (row.service_type === 'inst' && row.channel_id === Number(params.channel_id))) &&
          (!params.warning_level || row.warning_level === Number(params.warning_level)),
      )
      .sort((a, b) => (b.triggered_at ?? 0) - (a.triggered_at ?? 0))
      .map((row) => ({
        rule_snapshot: {
          rule_name: row.rule_name,
          warning_level: row.warning_level,
          operator: '',
          value: '',
          description: '',
        },
        operator: '',
        threshold_value: '',
        point_name: null,
        unit: null,
        ...originals.get(originalKey(row)),
        ...row,
        event_type: row.recovered_at == null ? ('trigger' as const) : ('recovery' as const),
        triggered_at: row.triggered_at!,
        recovered_at: row.recovered_at ?? undefined,
        device_name: row.device_name ?? null,
      }))
  }
  async function listLoader(
    params: Params,
  ): Promise<ApiResponse<TableDataResponse<HistoryAlarmData>>> {
    const current = ++version
    error.value = ''
    try {
      if (!sampleMode() && !params.channel_id) {
        const response = await Request.get<TableDataResponse<HistoryAlarmData>>(
          '/alarmApi/alert-events',
          params,
        )
        if (!response.success) throw new Error('Unable to load alarm records. Please retry.')
        return response
      }
      const rows = await scopedRows(params)
      return {
        success: true,
        code: 200,
        message: '',
        data: {
          list: rows.slice(
            (Number(params.page || 1) - 1) * Number(params.page_size || 20),
            Number(params.page || 1) * Number(params.page_size || 20),
          ),
          total: rows.length,
        },
      }
    } catch (cause) {
      if (current === version)
        error.value = cause instanceof Error ? cause.message : 'Unable to load alarm records.'
      throw cause
    }
  }
  async function exportLoader(params: Params, filename: string) {
    if (!sampleMode() && !params.channel_id) {
      await Request.download('/alarmApi/alert-events/export', params, filename)
      return
    }
    try {
      const rows = await scopedRows(params)
      downloadCsv(
        [
          [
            'Event ID',
            'Rule ID',
            'Rule Name',
            'Service Type',
            'Channel ID',
            'Device Name',
            'Data Type',
            'Point ID',
            'Point Name',
            'Warning Level',
            'Operator',
            'Threshold',
            'Trigger Value',
            'Recovery Value',
            'Event Type',
            'Triggered At',
            'Recovered At',
            'Duration (Seconds)',
          ],
          ...rows.map((row) => [
            row.id,
            row.rule_id,
            row.rule_name,
            row.service_type ?? '',
            row.channel_id,
            row.device_name ?? '',
            row.data_type,
            row.point_id,
            row.point_name ?? '',
            row.warning_level,
            row.operator,
            row.threshold_value,
            row.trigger_value ?? '',
            row.recovery_value ?? '',
            row.event_type,
            statisticsTooltipTime(row.triggered_at * 1000),
            row.recovered_at ? statisticsTooltipTime(row.recovered_at * 1000) : '',
            row.duration ?? '',
          ]),
        ],
        filename,
      )
    } catch (cause) {
      error.value = cause instanceof Error ? cause.message : 'Unable to export alarm records.'
      throw cause
    }
  }
  return { listLoader, exportLoader, error }
}
