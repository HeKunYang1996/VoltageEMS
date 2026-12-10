import Request, { type ApiResponse } from '@/utils/request'
import type { BatchQueryRequest, BatchQueryData } from '@/types/Statistics/OverView'

/**
 * 历史数据批量查询（hissrv :6004，前缀 /hisApi 保留）
 *
 * POST /hisApi/data/batch-query
 * 请求体：
 * {
 *   "start_time": "2026-12-09T00:00:00.000Z",
 *   "end_time":   "2026-12-09T06:00:00.000Z",
 *   "interval_seconds": 60,             // 聚合桶宽（秒）；给出后忽略 limit_per_series
 *   "limit_per_series": 5000,           // 旧字段，interval_seconds 存在时忽略
 *   "series": [
 *     { "redis_key": "inst:6:M", "point_id": "14" },
 *     { "redis_key": "inst:6:M", "point_id": "15" }
 *   ]
 * }
 * 说明：series 最多 20 条；单条 series 聚合后最多 5000 桶（客户端用 interval_seconds 保证）。
 *
 * 响应：
 * {
 *   "success": true, "code": 200, "message": "ok",
 *   "data": {
 *     "start_time": "2026-12-09T00:00:00+00:00",
 *     "end_time":   "2026-12-09T06:00:00+00:00",
 *     "interval_seconds": 60,
 *     "aggregation": "last",
 *     "series": [{
 *       "redis_key": "inst:6:M",
 *       "point_id": "14",
 *       "count": 6,
 *       "data": [{ "time": "2026-12-09T00:00:00+00:00", "value": 812.4 }]
 *     }]
 *   }
 * }
 * hissrv 返回 `time`，本函数统一归一为前端的 `timestamp`（ISO 8601）；
 * 无法解析的时间点被丢弃，`value` 为 null 表示该桶无采样。
 */
export const batchQueryHistory = async (
  data: BatchQueryRequest,
  signal?: AbortSignal,
): Promise<ApiResponse<BatchQueryData>> => {
  const response = await Request.post<BatchQueryData>(
    // Each history view owns its loading and cancellation scope. The global
    // duplicate-request handler must not cancel another view's history query.
    '/hisApi/data/batch-query',
    data,
    { signal, skipGlobalLoading: true },
  )
  // hissrv returns `time`; keep the existing frontend `timestamp` contract.
  if (response.data?.series) {
    response.data.series = response.data.series.map((series) => ({
      ...series,
      data: (series.data ?? []).flatMap((point) => {
        const timestamp = point.timestamp ?? (point as typeof point & { time?: string }).time
        const time = timestamp ? Date.parse(timestamp) : NaN
        return Number.isFinite(time)
          ? [{ timestamp: new Date(time).toISOString(), value: point.value }]
          : []
      }),
    }))
  }
  return response
}
