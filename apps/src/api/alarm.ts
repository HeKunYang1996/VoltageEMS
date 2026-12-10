import { Request } from '@/utils/request'
import type { CurrentAlarmResponse } from '@/types/alarm'
import type {
  RuleDetailResponse,
  RuleFormModel,
  UpdateAlarmRulePayload,
} from '@/types/ruleManagement'
import type { ApiResponse } from '@/types/user'

/**
 * 告警（alarmsrv :6007，前缀 /alarmApi 保留，由 nginx/vite 转发到服务根路径）
 *
 * GET /alarmApi/alerts?page=1&page_size=20
 *     &service_type=inst&channel_id={实例ID}&warning_level={1|2|3}
 *   请求参数（全部可选）：
 *     page, page_size        分页
 *     service_type           'inst'（设备/实例）或 'com'（通道）
 *     channel_id             实例 ID（service_type=inst）或通道 ID（service_type=com）
 *     warning_level          1 严重 / 2 警告 / 3 提示
 *     data_type              点位类型：T/S/C/A/M
 *     point_id               点位 ID
 *     status                 'active' | 'inactive'
 *   响应：
 *   {
 *     "success": true, "code": 200, "message": "ok",
 *     "data": {
 *       "list": [{
 *         "id": 12,
 *         "rule_id": 3,
 *         "rule_snapshot": { "rule_name": "PV over voltage", "warning_level": 2,
 *                            "operator": ">", "value": "800", "description": "" },
 *         "channel_id": 6,
 *         "data_type": "M",
 *         "point_id": 14,
 *         "rule_name": "PV over voltage",
 *         "warning_level": 2,
 *         "operator": ">",
 *         "threshold_value": 800,
 *         "current_value": 812.4,
 *         "status": "active",
 *         "triggered_at": 1765324800,
 *         "device_name": "Inverter A",
 *         "point_name": "DC Voltage",
 *         "unit": "V"
 *       }],
 *       "total": 1, "page": 1, "page_size": 20
 *     }
 *   }
 *   `triggered_at` 为 **Unix 秒**；`device_name` / `point_name` / `unit` 为触发时快照，
 *   设备或点位后续改名不会影响历史记录。
 *
 * GET /alarmApi/alert-events?start_time=&end_time=&channel_id=&warning_level=
 *     &page=&page_size=
 *   历史告警事件（含已恢复），`start_time` / `end_time` 同样是 **Unix 秒**。
 *   响应结构与 /alerts 相同，单条记录额外字段：
 *     trigger_value, recovery_value, event_type ('trigger'|'recovery'),
 *     recovered_at, duration（秒）
 *
 * GET /alarmApi/alert-events/export
 *   与列表相同的查询参数，返回 CSV 文件流（Content-Disposition: attachment）。
 *
 * 告警规则（同服务）
 *   GET    /alarmApi/rules/{id}            → data: 规则详情（含 flow_json / nodes_json）
 *   POST   /alarmApi/rules                 → 请求体 RuleFormModel，响应 data: { id }
 *   PUT    /alarmApi/rules/{id}            → 请求体 UpdateAlarmRulePayload
 *   DELETE /alarmApi/rules/{id}
 *   PATCH  /alarmApi/rules/{id}/enable
 *   PATCH  /alarmApi/rules/{id}/disable
 */
export const getCurrentAlarms = (params?: Record<string, unknown>) => {
  return Request.get<CurrentAlarmResponse>('/alarmApi/alerts', params)
}

export const getRuleDetail = (id: string | number): Promise<ApiResponse<RuleDetailResponse>> => {
  return Request.get(`/alarmApi/rules/${id}`)
}

export const createRule = (data: RuleFormModel) => {
  return Request.post('/alarmApi/rules', data)
}

export const updateRule = (id: string | number, data: UpdateAlarmRulePayload) => {
  return Request.put(`/alarmApi/rules/${id}`, data)
}

export const deleteRule = (id: string) => {
  return Request.delete(`/alarmApi/rules/${id}`)
}
export const enableRule = (id: string | number) => {
  return Request.patch(`/alarmApi/rules/${id}/enable`)
}
export const disableRule = (id: string | number) => {
  return Request.patch(`/alarmApi/rules/${id}/disable`)
}
