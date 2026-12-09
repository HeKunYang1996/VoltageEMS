<template>
  <section class="device-alarms">
    <DeviceAlarmHistory
      v-if="view === 'history'"
      :instance-id="instanceId"
      :mock="mock"
      :sample-points="samplePoints"
    >
      <template #leading><DeviceAlarmViewSwitch v-model="view" /></template>
    </DeviceAlarmHistory>
    <template v-else>
      <div class="device-alarms__filters vt-toolbar">
        <DeviceAlarmViewSwitch v-model="view" />
        <el-form inline class="vt-toolbar-form">
          <el-form-item label="Alarm Level:">
            <el-select v-model="draftLevel" fit-input-width clearable placeholder="All levels">
              <el-option
                v-for="(label, value) in LEVEL_LABELS"
                :key="value"
                :label="label"
                :value="Number(value)"
              />
            </el-select>
          </el-form-item>
        </el-form>
        <div class="device-alarms__actions">
          <IconButton type="warning" :icon="reloadIcon" text="Reload" @click="applyLevel(null)" />
          <IconButton
            type="primary"
            :icon="searchIcon"
            text="Search"
            @click="applyLevel(draftLevel)"
          />
        </div>
      </div>
      <el-alert
        v-if="error"
        title="Unable to load device alarms. Please try again."
        type="error"
        :closable="false"
        show-icon
      />
      <div class="device-alarms__table vt-table-shell">
        <el-table
          v-table-overflow
          :data="alarms"
          v-loading="loading"
          row-key="id"
          table-layout="fixed"
          height="100%"
          class="vt-table-content"
        >
          <template #empty>
            <div class="device-alarms__empty">
              <el-icon :class="{ 'is-error': error }"
                ><CircleCheckFilled v-if="!error" /><WarningFilled v-else
              /></el-icon>
              <strong>{{ error ? 'Alarm data unavailable' : 'No active alarms' }}</strong>
              <span v-if="!error">{{ instanceName }} is operating without active alarms.</span>
            </div>
          </template>
          <el-table-column
            prop="rule_name"
            label="Rule Name"
            min-width="125"
            show-overflow-tooltip
          >
            <template #default="{ row }">
              <span class="table-ellipsis__text vt-ellipsis">{{ row.rule_name }}</span>
            </template>
          </el-table-column>
          <el-table-column label="Alarm Level" min-width="120">
            <template #default="{ row }">
              <span :class="`alarm-level--${row.warning_level}`">{{
                severityLabel(row.warning_level)
              }}</span>
            </template>
          </el-table-column>
          <el-table-column
            prop="point_name"
            label="Point Name"
            min-width="115"
            show-overflow-tooltip
          >
            <template #default="{ row }">
              <span class="table-ellipsis__text vt-ellipsis">{{ row.point_name }}</span>
            </template>
          </el-table-column>
          <el-table-column label="Trigger Value" min-width="105">
            <template #default="{ row }">{{ formatValue(row.current_value, row.unit) }}</template>
          </el-table-column>
          <el-table-column label="Condition" min-width="105">
            <template #default="{ row }">{{ formatCondition(row) }}</template>
          </el-table-column>
          <el-table-column label="Triggered Time" min-width="150">
            <template #default="{ row }">{{
              formatDeviceSample(measurementTime(row.triggered_at))
            }}</template>
          </el-table-column>
        </el-table>
      </div>
      <div class="device-alarms__pagination vt-pagination">
        <el-pagination
          v-model:current-page="page"
          :page-size="20"
          :total="total"
          layout="total, prev, pager, next"
        />
      </div>
    </template>
  </section>
</template>
<script setup lang="ts">
import { ref, watch } from 'vue'
import { CircleCheckFilled, WarningFilled } from '@element-plus/icons-vue'
import DeviceAlarmHistory from './DeviceAlarmHistory.vue'
import DeviceAlarmViewSwitch, { type DeviceAlarmView } from './DeviceAlarmViewSwitch.vue'
import { getDeviceAlarms, type DeviceAlarm } from '@/api/deviceCenter'
import type { DeviceMetric } from '@/types/deviceCenter'
import { measurementTime } from '@/utils/deviceCenter'
import { formatDeviceSample } from '@/utils/deviceDetail'
import searchIcon from '@/assets/icons/table-search.svg'
import reloadIcon from '@/assets/icons/table-refresh.svg'
const props = withDefaults(
  defineProps<{
    instanceId: number
    instanceName: string
    mock: boolean
    /** Readings used to build illustrative alarms in mock mode. */
    samplePoints?: DeviceMetric[]
  }>(),
  { samplePoints: () => [] },
)
const LEVEL_LABELS = { 1: 'Critical Alarm', 2: 'Warning Alarm', 3: 'Info Alarm' } as const
const view = ref<DeviceAlarmView>('current')
/** The select is a draft; the table only follows it on Search, like the Alarm pages. */
const draftLevel = ref<number | null>(null)
const level = ref<number | null>(null)
function applyLevel(next: number | null) {
  draftLevel.value = next
  level.value = next
  page.value = 1
  revision.value++
}

/** Two illustrative alarms on this device's own numeric readings. */
function sampleAlarms(id: number): DeviceAlarm[] {
  const numeric = props.samplePoints.filter(
    (metric) =>
      metric.available &&
      !metric.tone &&
      Number.isFinite(parseFloat(metric.value.replace(/,/g, ''))),
  )
  return numeric.slice(0, 2).map((metric, index) => {
    const current = parseFloat(metric.value.replace(/,/g, ''))
    const high = index === 0
    return {
      id: -(index + 1),
      service_type: 'inst',
      channel_id: id,
      rule_name: `${metric.name} ${high ? 'high' : 'low'}`,
      operator: high ? '>' : '<',
      threshold_value: Number((current * (high ? 0.9 : 1.1)).toFixed(1)),
      point_name: metric.name,
      warning_level: high ? 1 : 2,
      current_value: current,
      unit: metric.unit,
      triggered_at: Date.now() - (index + 1) * 300_000,
      status: 'active',
    }
  })
}
function severityLabel(value: number) {
  return LEVEL_LABELS[value as keyof typeof LEVEL_LABELS] ?? 'Unknown'
}
function formatValue(value: number | string | null | undefined, unit?: string | null) {
  if (value === null || value === undefined || value === '') return '—'
  return unit ? `${value} ${unit}` : String(value)
}
function formatCondition(alarm: DeviceAlarm) {
  return alarm.operator && alarm.threshold_value != null
    ? `${alarm.operator} ${formatValue(alarm.threshold_value, alarm.unit)}`
    : '—'
}
const page = ref(1),
  revision = ref(0),
  loading = ref(false),
  error = ref(false),
  total = ref(0)
const alarms = ref<DeviceAlarm[]>([])
watch([() => props.instanceId, () => props.mock], () => {
  page.value = 1
  total.value = 0
})
watch(
  [() => props.instanceId, () => props.mock, page, revision, () => props.samplePoints.length > 0],
  async ([id, mock], _, onCleanup) => {
    let disposed = false
    onCleanup(() => {
      disposed = true
    })
    alarms.value = []
    error.value = false
    loading.value = false
    if (mock) {
      alarms.value = sampleAlarms(id).filter(
        (alarm) => !level.value || alarm.warning_level === level.value,
      )
      total.value = alarms.value.length
      return
    }
    loading.value = true
    try {
      const result = await getDeviceAlarms(id, page.value, level.value ?? undefined)
      if (!disposed) {
        alarms.value = result.list
        total.value = result.total
      }
    } catch {
      if (!disposed) error.value = true
    } finally {
      if (!disposed) loading.value = false
    }
  },
  { immediate: true },
)
</script>
<style scoped lang="scss">
.device-alarms {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  overflow: hidden;
  &__filters {
    flex-wrap: nowrap;
    flex-shrink: 0;
    gap: 0.2rem;
    :deep(.el-form--inline .el-form-item) {
      margin: 0;
      .el-form-item__label {
        margin-right: 0.12rem;
      }
    }
    :deep(.el-select) {
      width: 1.8rem;
    }
  }
  &__actions {
    display: flex;
    align-items: center;
    flex: none;
    gap: 0.16rem;
    margin-left: auto;
  }
  &__empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.06rem;
    padding: 0.4rem 0;
    line-height: 1.4;
    .el-icon {
      font-size: 0.36rem;
      color: var(--vt-color-success);
      opacity: 0.8;
      &.is-error {
        color: var(--vt-color-warning);
      }
    }
    strong {
      color: var(--vt-text-primary);
      font-size: var(--vt-font-size-base);
    }
    span {
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-sm);
    }
  }
  > .el-alert {
    flex-shrink: 0;
    margin-bottom: 0.12rem;
  }
  &__table {
    overflow: hidden;
  }
}
</style>
