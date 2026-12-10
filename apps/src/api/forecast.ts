/**
 * Forecast 预测模块 API
 * 对应 forecastsrv 服务（默认 http://<host>:36008，vite 代理前缀 /forecastApi）
 *
 * 该服务的响应是**裸 JSON**（不套 { code, message, data, success }），
 * 因此使用独立 axios 实例，不经过主应用的响应拦截器。
 *
 * 端点与结构：
 *
 * 1) GET /api/forecast/summary
 *    响应：
 *    {
 *      "total_pv_generation": 489.33,        // 当日 PV 预测发电量 kWh
 *      "total_load": 612.5,                  // 当日负荷预测用电量 kWh
 *      "self_consumption_ratio": 72.4,       // 自消纳率 %
 *      "net_power": -12.3,                   // 净功率 kW（正=外送，负=购电）
 *      "last_updated": "2026-12-10T00:00:00Z",
 *      "pv_generation_vs_yesterday_pct": 4.2,       // 无对比基准时为 null
 *      "load_vs_yesterday_pct": null,
 *      "self_consumption_vs_yesterday_pct": null,
 *      "net_power_vs_yesterday_pct": null,
 *      "battery_soc": 78.5,                  // 无储能时为 null
 *      "weather": {
 *        "temperature": 21.5, "humidity": 63, "ghi": 420.1, "dni": 380.2,
 *        "dhi": 96.4, "cloud_cover": 25, "wind_speed": 3.1,
 *        "weather_code": "partly_cloudy", "weather_text": "Partly cloudy"
 *      } | null
 *    }
 *
 * 2) GET /api/forecast/pv?start_time=&end_time=
 *    GET /api/forecast/load?start_time=&end_time=
 *    请求：start_time / end_time 均可省略（ISO 8601，省略表示服务端默认窗口）
 *    响应：
 *    {
 *      "target_type": "pv" | "load",
 *      "message": null,                      // 无数据时的原因说明
 *      "data": [{
 *        "ts": "2026-12-10T01:00:00Z",
 *        "predicted": 83.4,                  // 预测功率 kW
 *        "actual": 79.8,                     // 实际功率 kW；未来时段为 null
 *        "p10": 61.2, "p50": 83.4, "p90": 101.7,   // 分位数，无模型时为 null
 *        "weather": { ... } | null
 *      }]
 *    }
 *    说明：`ts` 为时间桶起点，等间隔（通常 1 小时）；前端由首尾时间戳推导窗口与间隔。
 *
 * 3) GET /api/forecast/accuracy?days=7
 *    响应：
 *    {
 *      "pv":   { "mae": 3.12, "mape": 6.4, "rmse": 4.98, "sample_count": 168 },
 *      "load": { "mae": 5.02, "mape": 8.1, "rmse": 6.77, "sample_count": 168 },
 *      "period_days": 7
 *    }
 *
 * 4) GET /api/forecast/suggestions
 *    响应：[{ "id": "sug-1", "title": "...", "description": "...",
 *             "recommended_action": "...", "suggestion_type": "shift_load",
 *             "priority": "high", "status": "open", "created_at": "2026-12-09T08:00:00Z" }]
 *
 * 5) GET /api/forecast/suggestions/{id} → 单条，结构同上
 *
 * 错误：服务不可用时返回 5xx 或网络错误；前端按 Promise reject 处理，不构造本地数据。
 */

import axios from 'axios'
import type {
  ForecastSummary,
  TimeSeriesResponse,
  AccuracyResponse,
  SchedulingSuggestion,
} from '@/types/forecast'

const forecastService = axios.create({
  baseURL: '/forecastApi',
  timeout: 30000,
  headers: { 'Content-Type': 'application/json' },
})

const BASE = '/api/forecast'

async function rawGet<T>(url: string, params?: Record<string, any>): Promise<T> {
  const res = await forecastService.get(url, { params })
  return res.data as T
}

/** 预测摘要 */
export function fetchForecastSummary(): Promise<ForecastSummary> {
  return rawGet<ForecastSummary>(`${BASE}/summary`)
}

/** PV 预测时序 */
export function fetchForecastPV(startTime?: string, endTime?: string): Promise<TimeSeriesResponse> {
  return rawGet<TimeSeriesResponse>(`${BASE}/pv`, { start_time: startTime, end_time: endTime })
}

/** 负荷预测时序 */
export function fetchForecastLoad(
  startTime?: string,
  endTime?: string,
): Promise<TimeSeriesResponse> {
  return rawGet<TimeSeriesResponse>(`${BASE}/load`, { start_time: startTime, end_time: endTime })
}

/** 预测准确率 */
export function fetchForecastAccuracy(days = 7): Promise<AccuracyResponse> {
  return rawGet<AccuracyResponse>(`${BASE}/accuracy`, { days })
}

/** 调度建议列表 */
export function fetchForecastSuggestions(): Promise<SchedulingSuggestion[]> {
  return rawGet<SchedulingSuggestion[]>(`${BASE}/suggestions`)
}

/** 调度建议详情 */
export function fetchForecastSuggestionDetail(id: string): Promise<SchedulingSuggestion> {
  return rawGet<SchedulingSuggestion>(`${BASE}/suggestions/${id}`)
}
