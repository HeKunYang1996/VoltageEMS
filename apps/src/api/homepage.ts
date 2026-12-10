/**
 * 首页点位配置与推送 API
 *
 * ── REST（apigateway :6005，前缀 /api 保留）──────────────────────────────────
 * GET /api/v1/homepage?page=1&limit=100&name={关键字}
 *   请求参数（全部可选）：
 *     page   页码，默认 1
 *     limit  每页数量，1-100，默认 20
 *     name   按点位名称模糊过滤
 *   响应：
 *   {
 *     "success": true, "message": "Calculated points retrieved",
 *     "data": {
 *       "items": [{
 *         "id": 1,
 *         "name": "PV Energy",
 *         "formula": "inst:6:M:1",      // "hash_key:field_id"；空字符串表示无取值
 *         "unit": "kWh",
 *         "imgurl": "icon-pv-energy",
 *         "description": "",
 *         "created_at": "2026-12-01T00:00:00Z",
 *         "updated_at": "2026-12-01T00:00:00Z"
 *       }],
 *       "total": 19, "page": 1, "limit": 100, "pages": 1
 *     }
 *   }
 *
 * GET   /api/v1/homepage/{id}   → data: 单个点位（结构同上）
 * PUT   /api/v1/homepage/{id}   → 请求体：{ name?, formula?, unit?, imgurl?, description? }（部分更新）
 * POST  /api/v1/homepage/reset  → 恢复默认点位配置
 *
 * ── WebSocket（apigateway :6005 /ws）────────────────────────────────────────
 * 客户端订阅：
 * { "id": "sub-1", "type": "subscribe", "timestamp": "",
 *   "data": { "source": "homepage", "interval": 1000 } }
 *
 * 服务端推送（每个 interval 一次全量快照）：
 * {
 *   "type": "homepage_batch",
 *   "id": "homepage_batch_1765324800000",
 *   "timestamp": 1765324800000,
 *   "data": {
 *     "updates": [{
 *       "id": 1,
 *       "name": "PV Energy",
 *       "values": 12800.4,          // 无取值（formula 为空或 Redis 缺字段）时为 null
 *       "ts": 1765324790000,        // 采样时间；缺失或 <= 0 表示该点无有效采样
 *       "unit": "kWh",
 *       "imgurl": "icon-pv-energy"
 *     }]
 *   }
 * }
 * 说明：
 * - `updates` 是**全量**快照，前端每次整体替换，必须丢弃已移除的点位；
 * - `ts` 是测量时间而非推送时间，`ts <= 0` 或缺失时该点位按 “-” 展示，不得用 0 兜底。
 */

import { Request } from '@/utils/request'

/** 首页计算点位项（API 返回的单项） */
export interface HomepagePointItem {
  id: number
  name: string
  formula: string
  unit: string
  imgurl: string
  description: string
  created_at: string
  updated_at: string
}

/** 首页点位列表响应 */
export interface HomepagePointsResponse {
  items: HomepagePointItem[]
  total: number
  page: number
  limit: number
  pages: number
}

/** 用于首页展示的点位（含 value 占位，供 WebSocket 更新） */
export interface HomepageDisplayPoint {
  id: number
  name: string
  unit: string
  value: string | number
}

/**
 * 获取首页计算点位列表
 * @param limit 每页数量，默认 100
 */
export function getHomepagePoints(limit = 100) {
  return Request.get<HomepagePointsResponse>('/api/v1/homepage', {
    limit,
  })
}
