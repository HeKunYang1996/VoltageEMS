import { describe, it, expect, vi, beforeEach } from 'vitest'
import { Request } from '@/utils/request'
import { downloadCsv } from '@/utils/csv'
import { readCompleteAlarms, useAlarmHistorySource } from '../useAlarmHistorySource'
import { resolveStatisticsRange } from '@/utils/productionStatistics'
import { createStatisticsSampleAlarms } from '@/utils/statisticsSample'
import { summarizeStatisticsAlarms } from '@/utils/statisticsAlarms'
vi.mock('@/utils/csv', () => ({ downloadCsv: vi.fn() }))
vi.mock('@/utils/request', () => ({ Request: { get: vi.fn(), download: vi.fn() } }))
const row = (id: number, device: number) => ({
  id,
  channel_id: device,
  service_type: 'inst',
  rule_id: id,
  data_type: 'M',
  point_id: 1,
  rule_name: `Alarm ${id}`,
  warning_level: 2,
  triggered_at: 100,
  recovered_at: 150,
  device_name: `Device ${device}`,
})
const ok = (list: unknown[], total = list.length) => ({
  success: true,
  code: 200,
  message: '',
  data: { list, total },
})
beforeEach(() => vi.resetAllMocks())
describe('alarm device drilldown', () => {
  it('reads all history pages before device filtering, then paginates the filtered total', async () => {
    vi.mocked(Request.get).mockImplementation(async (path, params: any) => {
      if (path.endsWith('/alerts')) return ok([]) as any
      return ok(
        params.page === 1
          ? Array.from({ length: 200 }, (_, i) => row(i + 1, 1))
          : [row(201, 2), row(202, 2)],
        202,
      ) as any
    })
    const source = useAlarmHistorySource(() => false)
    const result = await source.listLoader({
      channel_id: 2,
      start_time: 0,
      end_time: 200,
      page: 2,
      page_size: 1,
    })
    expect(result.data.total).toBe(2)
    expect(result.data.list?.map((r) => r.id)).toEqual([202])
    expect(
      vi.mocked(Request.get).mock.calls.filter(([path]) => path.endsWith('/alert-events')),
    ).toHaveLength(2)
    expect(source.error.value).toBe('')
  })
  it('withholds incomplete records rather than reporting a partial total', async () => {
    vi.mocked(Request.get).mockResolvedValue(ok([row(1, 2)], 2) as any)
    await expect(readCompleteAlarms('/alarmApi/alert-events', {})).rejects.toThrow(
      'shorter time range',
    )
  })
  it('preserves the sample period and device count from the ranking without calling live APIs', async () => {
    const range = resolveStatisticsRange('day', '2026-11-10', '', null)!
    const fixture = createStatisticsSampleAlarms(range)
    const ranking = summarizeStatisticsAlarms(fixture.active, fixture.events, range, range.end)
    const source = useAlarmHistorySource(() => true)
    const device = ranking.deviceTop5[0]!
    const result = await source.listLoader({
      channel_id: device.id,
      start_time: range.start / 1000,
      end_time: range.end / 1000 - 1,
      page: 1,
      page_size: 20,
    })
    expect(result.data.total).toBe(device.total)
    expect(result.data.list?.every((r) => r.channel_id === device.id)).toBe(true)
    expect(Request.get).not.toHaveBeenCalled()
  })
  it('merges active alarms and recovery history without counting an episode twice', async () => {
    const recovered = row(1, 2)
    vi.mocked(Request.get).mockImplementation(
      async (path) =>
        ok(
          path.endsWith('/alerts') ? [{ ...recovered, id: 3, recovered_at: null }] : [recovered],
        ) as any,
    )
    const result = await useAlarmHistorySource(() => false).listLoader({
      channel_id: 2,
      start_time: 0,
      end_time: 200,
    })
    expect(result.data.total).toBe(1)
    expect(result.data.list?.[0]?.recovered_at).toBe(150)
  })
  it('keeps the original 18-column export schema and the exact device scope', async () => {
    vi.mocked(Request.get).mockImplementation(
      async (path) =>
        ok(
          path.endsWith('/alerts')
            ? []
            : [
                {
                  ...row(1, 2),
                  point_name: 'Voltage',
                  trigger_value: 240,
                  recovery_value: 220,
                  duration: 50,
                },
                row(2, 3),
              ],
        ) as any,
    )
    await useAlarmHistorySource(() => false).exportLoader(
      { channel_id: 2, start_time: 0, end_time: 200 },
      'alarms.csv',
    )
    const [rows] = vi.mocked(downloadCsv).mock.calls[0]!
    expect(rows[0]).toHaveLength(18)
    expect(rows).toHaveLength(2)
    expect(rows[1]?.[4]).toBe(2)
    expect(rows[1]?.[8]).toBe('Voltage')
    expect(rows[1]?.[12]).toBe(240)
    expect(rows[1]?.[13]).toBe(220)
    expect(rows[1]?.[17]).toBe(50)
  })
  it('does not mix snapshots when current and history tables reuse the same numeric ID', async () => {
    vi.mocked(Request.get).mockImplementation(
      async (path) =>
        ok(
          path.endsWith('/alerts')
            ? [{ ...row(1, 3), recovered_at: null, point_name: 'Other device', trigger_value: 99 }]
            : [{ ...row(1, 2), point_name: 'Selected device', trigger_value: 12 }],
        ) as any,
    )
    const response = await useAlarmHistorySource(() => false).listLoader({
      channel_id: 2,
      start_time: 0,
      end_time: 200,
    })
    expect(response.data.list?.[0]?.point_name).toBe('Selected device')
    expect(response.data.list?.[0]?.trigger_value).toBe(12)
  })
})
