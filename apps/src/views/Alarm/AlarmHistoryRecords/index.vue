<template>
  <div class="alarm-records vt-page-shell">
    <LoadingBg :loading="loading">
      <el-alert v-if="sourceError" :title="sourceError" type="error" :closable="false" show-icon />
      <div class="alarm-records__toolbar vt-toolbar">
        <div class="alarm-records__toolbar-left vt-toolbar__left" ref="toolbarLeftRef">
          <el-form :model="filters" inline class="alarm-records__toolbar-form vt-toolbar-form">
            <el-form-item label="Device:">
              <el-select
                v-model="filters.channel_id"
                filterable
                clearable
                placeholder="All devices"
                :append-to="toolbarLeftRef"
              >
                <el-option
                  v-for="device in deviceOptions"
                  :key="device.id"
                  :label="device.name"
                  :value="device.id"
                />
              </el-select>
            </el-form-item>
            <el-form-item label="Alarm Level:">
              <el-select
                fit-input-width
                v-model="filters.warning_level"
                :append-to="toolbarLeftRef"
                clearable
                placeholder="Please select alarm level"
              >
                <el-option label="Critical Alarm" :value="1" />
                <el-option label="Warning Alarm" :value="2" />
                <el-option label="Info Alarm" :value="3" />
              </el-select>
            </el-form-item>
            <el-form-item label="Time Range:" class="alarm-records__time-range">
              <el-date-picker
                v-model="timeRange"
                type="datetimerange"
                range-separator="To"
                start-placeholder="Start time"
                end-placeholder="End time"
                format="YYYY-MM-DD HH:mm:ss"
                value-format="YYYY-MM-DD HH:mm:ss"
                :default-time="defaultTime"
                :teleported="false"
                clearable
              />
            </el-form-item>
          </el-form>
        </div>

        <div class="alarm-records__toolbar-right vt-toolbar__right">
          <IconButton
            type="warning"
            :icon="reloadIcon"
            text="Reload"
            custom-class="alarm-records__btn"
            @click="reloadFilters"
          />
          <IconButton
            type="primary"
            :icon="searchIcon"
            text="Search"
            custom-class="alarm-records__btn"
            @click="fetchTableData(true)"
          />
          <IconButton
            type="primary"
            :icon="alarmExportIcon"
            text="Export"
            custom-class="alarm-records__btn"
            @click="exportData(`Alarm_History_${Date.now().toString()}.csv`)"
          />
        </div>
      </div>

      <!-- 琛ㄦ牸 -->
      <div class="alarm-records__table vt-table-shell">
        <el-table
          v-table-overflow
          height="100%"
          :data="tableData"
          class="alarm-records__table-content vt-table-content"
          table-layout="fixed"
          align="left"
        >
          <el-table-column
            prop="rule_name"
            label="Rule Name"
            min-width="130"
            class-name="table-ellipsis"
            show-overflow-tooltip
          >
            <template #default="{ row }">
              <span class="table-ellipsis__text vt-ellipsis">{{ row.rule_name }}</span>
            </template>
          </el-table-column>
          <el-table-column prop="warning_level" label="Alarm Level" :min-width="125">
            <template #default="scope">
              <span
                class="alarm-records__table-level-text"
                :class="`alarm-level--${scope.row.warning_level}`"
              >
                {{ warningLevelText[scope.row.warning_level as 1 | 2 | 3] || '-' }}
              </span>
            </template>
          </el-table-column>
          <el-table-column
            prop="device_name"
            label="Device Name"
            min-width="130"
            class-name="table-ellipsis"
            show-overflow-tooltip
          >
            <template #default="{ row }">
              <span class="table-ellipsis__text vt-ellipsis">{{ row.device_name || '-' }}</span>
            </template>
          </el-table-column>
          <el-table-column
            prop="point_name"
            label="Point Name"
            min-width="120"
            class-name="table-ellipsis"
            show-overflow-tooltip
          >
            <template #default="{ row }">
              <span class="table-ellipsis__text vt-ellipsis">{{ row.point_name || '-' }}</span>
            </template>
          </el-table-column>
          <el-table-column label="Trigger Value" :min-width="105">
            <template #default="{ row }">{{ formatValue(row.trigger_value, row.unit) }}</template>
          </el-table-column>

          <el-table-column
            prop="triggered_at"
            label="Start Time"
            min-width="145"
            class-name="table-ellipsis"
            show-overflow-tooltip
          >
            <template #default="{ row }">
              <span class="table-ellipsis__text vt-ellipsis">{{
                formatDateTime(row.triggered_at)
              }}</span>
            </template>
          </el-table-column>
          <el-table-column
            prop="recovered_at"
            label="End Time"
            min-width="145"
            class-name="table-ellipsis"
            show-overflow-tooltip
          >
            <template #default="{ row }">
              <span class="table-ellipsis__text vt-ellipsis">{{
                formatDateTime(row.recovered_at)
              }}</span>
            </template>
          </el-table-column>
        </el-table>

        <!-- 鍒嗛〉缁勪欢 -->
        <div id="alarm-history-pagination-anchor" class="alarm-records__pagination vt-pagination">
          <el-pagination
            v-model:current-page="pagination.page"
            v-model:page-size="pagination.pageSize"
            :page-sizes="[10, 20, 50, 100]"
            :total="pagination.total"
            layout="total, sizes, prev, pager, next"
            :teleported="false"
            append-size-to="#alarm-history-pagination-anchor"
            @size-change="handlePageSizeChange"
            @current-change="handlePageChange"
          />
        </div>
      </div>
    </LoadingBg>
  </div>
</template>

<script setup lang="ts">
import type { HistoryAlarmData } from '@/types/alarm'
import dayjs from 'dayjs'
import { useTableData } from '@/composables/useTableData'
import { computed, onMounted, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { getAllInstances } from '@/api/devicesManagement'
import { useAlarmHistorySource } from '@/composables/useAlarmHistorySource'
import { createStatisticsSampleAlarms } from '@/utils/statisticsSample'
import { isSampleDataEnabled } from '@/utils/sampleData'
const route = useRoute()
const sampleMode = computed(() => isSampleDataEnabled() && route.query.data === 'sample')
const {
  listLoader,
  exportLoader,
  error: sourceError,
} = useAlarmHistorySource(() => sampleMode.value)
const liveDevices = ref<Array<{ id: number; name: string }>>([])
const deviceOptions = computed(() => {
  const devices = new Map(liveDevices.value.map((device) => [device.id, device]))
  if (sampleMode.value) {
    devices.clear()
    const start = Number(route.query.start_time) * 1000,
      end = (Number(route.query.end_time) + 1) * 1000
    if (
      Number.isFinite(start) &&
      Number.isFinite(end) &&
      end > start &&
      end - start <= 93 * 86400000
    ) {
      const sample = createStatisticsSampleAlarms({ start, end, startDate: '', endDate: '' })
      for (const row of [...sample.active, ...sample.events])
        devices.set(row.channel_id, {
          id: row.channel_id,
          name: row.device_name || `Device #${row.channel_id}`,
        })
    }
  }
  const id = Number(route.query.instanceId)
  if (Number.isSafeInteger(id) && id > 0 && !devices.has(id))
    devices.set(id, { id, name: String(route.query.deviceName || `Device #${id}`) })
  return [...devices.values()]
})
onMounted(async () => {
  if (sampleMode.value) return
  try {
    const response = await getAllInstances()
    if (response.success)
      liveDevices.value = (response.data.list || []).map((device) => ({
        id: device.id,
        name: device.name,
      }))
  } catch {
    /* The selected device remains available if metadata is unavailable. */
  }
})

import alarmExportIcon from '@/assets/icons/alarm-export.svg'
import searchIcon from '@/assets/icons/table-search.svg'
import reloadIcon from '@/assets/icons/table-refresh.svg'
const toolbarLeftRef = ref<HTMLElement | null>(null)
const warningLevelText = {
  1: 'Critical Alarm',
  2: 'Warning Alarm',
  3: 'Info Alarm',
}

const defaultTime = [new Date(2000, 0, 1, 0, 0, 0), new Date(2000, 0, 1, 23, 59, 59)]

// format trigger value with unit
const formatValue = (value: number | string | null | undefined, unit?: string | null): string => {
  if (value === null || value === undefined || value === '') return '-'
  const v = typeof value === 'number' ? value : Number(value)
  const num = Number.isFinite(v) ? v : value
  return unit ? `${num} ${unit}` : String(num)
}
// 浣跨敤 useTableData composable
const {
  loading,
  tableData,
  pagination,
  handlePageSizeChange,
  handlePageChange,
  fetchTableData,
  filters,
  exportData,
  reloadFilters: _reloadFilters,
} = useTableData<HistoryAlarmData>({
  listUrl: '/alarmApi/alert-events',
  listLoader,
  exportLoader,
  exportUrl: '/alarmApi/alert-events/export',
  enableExport: true,
  defaultPageSize: 20,
})

// Keep the displayed local time in sync with the Unix-second API filters.
const timeRange = computed<string[] | null>({
  get: () => {
    if (filters.start_time == null && filters.end_time == null) return null
    return [filters.start_time, filters.end_time].map((value) =>
      value == null ? '' : dayjs.unix(value).format('YYYY-MM-DD HH:mm:ss'),
    )
  },
  set: (value) => {
    filters.start_time = value?.[0] ? dayjs(value[0]).unix() : null
    filters.end_time = value?.[1] ? dayjs(value[1]).unix() : null
  },
})

// 閲嶇疆鏃跺悓姝ユ竻绌烘棩鏈熼€夋嫨鍣ㄦ樉绀哄€?
const reloadFilters = () => {
  if (sampleMode.value) {
    filters.channel_id = null
    filters.warning_level = null
    void fetchTableData(true)
    return
  }
  _reloadFilters()
}

// 鍒濆鍖杅ilters
filters.warning_level = null
filters.start_time = null
filters.end_time = null
filters.channel_id = null
function applyRouteScope() {
  const id = Number(route.query.instanceId)
  filters.channel_id = Number.isSafeInteger(id) && id > 0 ? id : null
  for (const key of ['start_time', 'end_time']) {
    const raw = route.query[key]
    filters[key] =
      typeof raw === 'string' && /^\d+$/.test(raw) && Number.isSafeInteger(Number(raw))
        ? Number(raw)
        : null
  }
}
applyRouteScope()
watch(
  () => [route.query.instanceId, route.query.start_time, route.query.end_time, route.query.data],
  () => {
    applyRouteScope()
    void fetchTableData(true)
  },
)

// 鏍煎紡鍖栨椂闂达紙鏀寔 Unix 绉掓椂闂存埑鍜屾棩鏈熷瓧绗︿覆锛?
const formatDateTime = (dateTime: number | string | null | undefined): string => {
  if (dateTime === null || dateTime === undefined || dateTime === '') return '-'
  try {
    // Unix 鏃堕棿鎴充负绉掞紝闇€杞崲涓烘绉?
    const date = typeof dateTime === 'number' ? new Date(dateTime * 1000) : new Date(dateTime)
    if (isNaN(date.getTime())) return String(dateTime)
    const year = date.getFullYear()
    const month = String(date.getMonth() + 1).padStart(2, '0')
    const day = String(date.getDate()).padStart(2, '0')
    const hours = String(date.getHours()).padStart(2, '0')
    const minutes = String(date.getMinutes()).padStart(2, '0')
    const seconds = String(date.getSeconds()).padStart(2, '0')
    return `${year}-${month}-${day} ${hours}:${minutes}:${seconds}`
  } catch {
    return String(dateTime)
  }
}

// 澶勭悊瀵煎嚭
</script>

<style scoped lang="scss">
.alarm-records {
  position: relative;
  height: 100%;
  display: flex;
  flex-direction: column;

  .alarm-records__sample {
    align-self: flex-start;
    width: auto;
    margin-bottom: 0.08rem;
  }

  .alarm-records__toolbar {
    flex-wrap: nowrap;
    gap: 0.2rem;

    .alarm-records__toolbar-left {
      position: relative;
      display: flex;
      align-items: center;
      flex: 1;
      min-width: 0;
    }

    .alarm-records__toolbar-form {
      display: flex;
      align-items: center;
      flex-wrap: nowrap;
      gap: 0.2rem;
      width: 100%;
    }

    .alarm-records__toolbar-right {
      flex: none;
      flex-wrap: nowrap;
      display: flex;
      align-items: center;
      gap: 0.16rem;

      .alarm-records__btn {
        display: flex;
        align-items: center;
        gap: 0.1rem;
      }
    }
  }

  .alarm-records__table {
    height: calc(100% - 0.52rem);
    width: 100%;
    display: flex;
    flex-direction: column;

    .alarm-records__table-content {
      width: 100%;
      height: calc(100% - 0.92rem);

      .alarm-records__table-level-text {
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
      }
    }
  }

  :deep(.alarm-records__toolbar-form.el-form--inline .el-form-item) {
    flex: none;
    margin: 0;

    .el-form-item__label {
      margin-right: 0.12rem;
    }

    .el-form-item__content {
      min-width: 0;
    }

    .el-select {
      width: 2.3rem;
    }
  }

  :deep(.alarm-records__time-range .el-date-editor.el-range-editor) {
    width: 4.8rem;
    flex: none;
  }
}
</style>
