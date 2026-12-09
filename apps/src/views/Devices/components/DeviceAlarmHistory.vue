<template>
  <div class="device-alarm-history">
    <div class="device-alarm-history__toolbar vt-toolbar">
      <slot name="leading" />
      <el-form :model="filters" inline class="device-alarm-history__form vt-toolbar-form">
        <el-form-item label="Alarm Level:">
          <el-select
            v-model="filters.warning_level"
            fit-input-width
            clearable
            placeholder="All levels"
          >
            <el-option
              v-for="(label, level) in LEVEL_LABELS"
              :key="level"
              :label="label"
              :value="Number(level)"
            />
          </el-select>
        </el-form-item>
        <el-form-item label="Time Range:" class="device-alarm-history__range">
          <el-date-picker
            v-model="timeRange"
            type="datetimerange"
            range-separator="To"
            start-placeholder="Start time"
            end-placeholder="End time"
            format="YYYY-MM-DD HH:mm:ss"
            value-format="YYYY-MM-DD HH:mm:ss"
            :default-time="defaultTime"
            clearable
          />
        </el-form-item>
      </el-form>
      <div class="device-alarm-history__actions">
        <IconButton type="warning" :icon="reloadIcon" text="Reload" @click="reloadFilters" />
        <IconButton type="primary" :icon="searchIcon" text="Search" @click="fetchTableData(true)" />
      </div>
    </div>
    <el-alert v-if="sourceError" :title="sourceError" type="error" :closable="false" show-icon />
    <div class="device-alarm-history__table vt-table-shell">
      <el-table
        v-table-overflow
        v-loading="loading"
        :data="tableData"
        row-key="id"
        table-layout="fixed"
        height="100%"
        class="vt-table-content"
      >
        <template #empty>
          <span class="device-alarm-history__empty">No alarm history for this device</span>
        </template>
        <el-table-column prop="rule_name" label="Rule Name" min-width="125" show-overflow-tooltip >
          <template #default="{ row }">
            <span class="table-ellipsis__text vt-ellipsis">{{ row.rule_name }}</span>
          </template>
        </el-table-column>
        <el-table-column label="Alarm Level" min-width="120">
          <template #default="{ row }">
            <span :class="`alarm-level--${row.warning_level}`">{{
              LEVEL_LABELS[row.warning_level as 1 | 2 | 3] ?? '—'
            }}</span>
          </template>
        </el-table-column>
        <el-table-column label="Point Name" min-width="115" show-overflow-tooltip>
          <template #default="{ row }">
            <span class="table-ellipsis__text vt-ellipsis">{{ row.point_name || '—' }}</span>
          </template>
        </el-table-column>
        <el-table-column label="Trigger Value" min-width="105">
          <template #default="{ row }">{{ formatValue(row.trigger_value, row.unit) }}</template>
        </el-table-column>
        <el-table-column label="Start Time" min-width="145">
          <template #default="{ row }">{{ formatTime(row.triggered_at) }}</template>
        </el-table-column>
        <el-table-column label="End Time" min-width="145">
          <template #default="{ row }">{{ formatTime(row.recovered_at) }}</template>
        </el-table-column>
      </el-table>
    </div>
    <div class="device-alarm-history__pagination vt-pagination">
      <el-pagination
        v-model:current-page="pagination.page"
        v-model:page-size="pagination.pageSize"
        :page-sizes="[10, 20, 50, 100]"
        :total="pagination.total"
        layout="total, sizes, prev, pager, next"
        @size-change="handlePageSizeChange"
        @current-change="handlePageChange"
      />
    </div>
  </div>
</template>
<script setup lang="ts">
import { computed, watch } from 'vue'
import dayjs from 'dayjs'
import type { HistoryAlarmData } from '@/types/alarm'
import type { DeviceMetric } from '@/types/deviceCenter'
import { useTableData } from '@/composables/useTableData'
import { useAlarmHistorySource } from '@/composables/useAlarmHistorySource'
import { sampleAlarmHistory } from '@/utils/deviceCenterSample'
import searchIcon from '@/assets/icons/table-search.svg'
import reloadIcon from '@/assets/icons/table-refresh.svg'

const props = withDefaults(
  defineProps<{
    instanceId: number
    mock: boolean
    samplePoints?: DeviceMetric[]
  }>(),
  { samplePoints: () => [] },
)
const LEVEL_LABELS = { 1: 'Critical Alarm', 2: 'Warning Alarm', 3: 'Info Alarm' } as const
const defaultTime = [new Date(2000, 0, 1, 0, 0, 0), new Date(2000, 0, 1, 23, 59, 59)]
const source = useAlarmHistorySource(() => false)
const sourceError = computed(() => (props.mock ? '' : source.error.value))

function sampleRows(params: Record<string, any>) {
  return sampleAlarmHistory(props.instanceId, props.samplePoints, Date.now()).filter(
    (row) =>
      (!params.warning_level || row.warning_level === Number(params.warning_level)) &&
      (params.start_time == null || row.triggered_at >= Number(params.start_time)) &&
      (params.end_time == null || row.triggered_at <= Number(params.end_time)),
  )
}

const {
  loading,
  tableData,
  pagination,
  filters,
  fetchTableData,
  reloadFilters,
  handlePageSizeChange,
  handlePageChange,
} = useTableData<HistoryAlarmData>({
  listUrl: '/alarmApi/alert-events',
  defaultPageSize: 20,
  fixedParams: () => ({ channel_id: props.instanceId }),
  listLoader: async (params) => {
    if (!props.mock) return source.listLoader(params)
    const rows = sampleRows(params)
    const page = Number(params.page || 1),
      size = Number(params.page_size || 20)
    return {
      success: true,
      code: 200,
      message: '',
      data: { list: rows.slice((page - 1) * size, page * size), total: rows.length },
    }
  },
})
filters.warning_level = null
filters.start_time = null
filters.end_time = null

const timeRange = computed<string[] | null>({
  get: () =>
    filters.start_time == null && filters.end_time == null
      ? null
      : [filters.start_time, filters.end_time].map((value) =>
          value == null ? '' : dayjs.unix(value).format('YYYY-MM-DD HH:mm:ss'),
        ),
  set: (value) => {
    filters.start_time = value?.[0] ? dayjs(value[0]).unix() : null
    filters.end_time = value?.[1] ? dayjs(value[1]).unix() : null
  },
})

watch(
  () => [props.mock, props.samplePoints.length > 0],
  () => void fetchTableData(true),
)

function formatValue(value: number | string | null | undefined, unit?: string | null) {
  if (value === null || value === undefined || value === '') return '—'
  return unit ? `${value} ${unit}` : String(value)
}
function formatTime(seconds: number | null | undefined) {
  return seconds ? dayjs.unix(seconds).format('YYYY-MM-DD HH:mm:ss') : '—'
}
</script>
<style scoped lang="scss">
.device-alarm-history {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
  &__toolbar {
    flex-wrap: nowrap;
    flex-shrink: 0;
    gap: 0.2rem;
  }
  &__form {
    display: flex;
    align-items: center;
    flex-wrap: nowrap;
    gap: 0.2rem;
    min-width: 0;
  }
  &__actions {
    display: flex;
    align-items: center;
    flex: none;
    gap: 0.16rem;
    margin-left: auto;
  }
  > .el-alert {
    flex-shrink: 0;
    margin-bottom: 0.12rem;
  }
  &__table {
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }
  &__empty {
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-sm);
  }
  :deep(.el-form--inline .el-form-item) {
    flex: none;
    margin: 0;
    .el-form-item__label {
      margin-right: 0.12rem;
    }
  }
  :deep(.el-select) {
    width: 1.8rem;
  }
  :deep(.device-alarm-history__range .el-date-editor.el-range-editor) {
    width: 4.2rem;
  }
}
</style>
