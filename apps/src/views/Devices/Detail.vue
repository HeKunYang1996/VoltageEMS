<template>
  <div class="voltage-class device-detail vt-page-shell">
    <LoadingBg class="device-detail__layout" :loading="loading">
      <el-button v-if="!device" text :icon="ArrowLeft" @click="back"> Back to Device </el-button>
      <el-alert v-if="error" :title="error" type="error" :closable="false" show-icon />
      <template v-if="device">
        <header class="device-detail__header">
          <div class="device-detail__identity">
            <button
              class="device-detail__back"
              type="button"
              aria-label="Back to Device"
              title="Back to Device"
              @click="back"
            >
              <el-icon><ArrowLeft /></el-icon>
            </button>
            <DeviceGlyph :kind="device.kind" :product-name="device.product_name" />
            <div>
              <h1>{{ device.instance_name }}</h1>
              <span>{{ device.typeLabel }} · #{{ device.instance_id }}</span>
            </div>
          </div>
          <div class="device-detail__meta">
            <div class="device-detail__connection" :class="`is-${device.connectionState.status}`">
              <el-icon>
                <CircleCheckFilled v-if="device.connectionState.status === 'connected'" />
                <WarningFilled v-else-if="device.connectionState.status === 'disconnected'" />
                <WarningFilled v-else />
              </el-icon>
              <span
                ><small>Connection</small><strong>{{ device.connectionState.text }}</strong></span
              >
            </div>
            <div class="device-detail__sample">
              <el-icon><Clock /></el-icon>
              <span
                ><small>Last updated</small>
                <strong>{{
                  formatDeviceSample(useMock ? hybridPreviewTimestamp : device.updatedAt)
                }}</strong>
                <el-tooltip
                  v-if="!useMock && device.quality !== 'fresh' && device.quality !== 'missing'"
                  :content="sampleQualityHint"
                  placement="bottom-end"
                  :show-after="200"
                  :popper-style="{ maxWidth: '320px', fontSize: '12px', lineHeight: '1.5' }"
                >
                  <small
                    class="device-detail__quality"
                    :class="`is-${device.quality}`"
                    tabindex="0"
                  >
                    {{ qualityLabel(device.quality) }}
                  </small>
                </el-tooltip>
              </span>
            </div>
          </div>
        </header>
        <nav v-if="related.length" class="device-detail__related" aria-label="Related devices">
          <span>Related devices</span>
          <el-button
            v-for="item in related"
            :key="item.instance_id"
            text
            :aria-label="`View ${item.instance_name} details`"
            :title="item.instance_name"
            @click="openRelated(item.instance_id)"
          >
            <DeviceGlyph :kind="item.kind" :product-name="item.product_name" />
            <span class="device-detail__related-name">{{ item.instance_name }}</span
            ><el-icon><ArrowRight /></el-icon>
          </el-button>
        </nav>
        <el-tabs v-model="activeTab" class="device-detail__tabs">
          <el-tab-pane label="Monitoring data" name="overview">
            <DeviceMonitor
              v-if="activeTab === 'overview'"
              :key="device.instance_id"
              :instance-id="device.instance_id"
              :metrics="monitorMetrics"
              :featured-ids="featuredIds"
              :mock="useMock || sampleMode"
              :reference-time="useMock ? hybridPreviewTimestamp : device.updatedAt"
              :dimmed="monitorDimmed"
            >
              <template #actions>
                <el-button :icon="Connection" @click="channelsOpen = true">
                  View device channels
                </el-button>
              </template>
            </DeviceMonitor>
          </el-tab-pane>
          <el-tab-pane label="Device alarms" name="alarms"
            ><DeviceAlarms
              v-if="activeTab === 'alarms'"
              :key="device.instance_id"
              :instance-id="device.instance_id"
              :instance-name="device.instance_name"
              :mock="useMock || sampleMode"
              :sample-points="monitorMetrics"
          /></el-tab-pane>
          <el-tab-pane
            v-if="canControl && !useMock && !sampleMode"
            label="Device control"
            name="control"
            class="device-detail__information"
            ><DeviceActionPanel
              v-if="activeTab === 'control'"
              :key="device.instance_id"
              :instance-id="device.instance_id"
              :instance-name="device.instance_name"
          /></el-tab-pane>
          <el-tab-pane
            label="Device information"
            name="information"
            class="device-detail__information"
            ><DeviceProperties
              :properties="displayProperties"
              :loading="propertyLoading && !useMock"
              :error="propertyError && !useMock"
          /></el-tab-pane>
        </el-tabs>
        <FormDialog
          ref="channelDialogRef"
          :title="`Device channels · ${device.instance_name}`"
          width="min(94vw, 1440px)"
          dialog-class="device-channel-dialog"
          :append-to-body="true"
          :modal-append-to-body="true"
          destroy-on-close
          @close="channelsOpen = false"
        >
          <template #dialog-body>
            <div class="device-detail__channels">
              <InstanceValueMonitoring
                v-if="channelsOpen"
                :key="device.instance_id"
                :instance-ids="[device.instance_id]"
              />
            </div>
          </template>
          <template #dialog-footer>
            <el-button @click="channelsOpen = false">Close</el-button>
          </template>
        </FormDialog>
      </template>
      <el-empty
        v-else-if="!loading && !error"
        description="Device is not available in the saved topology"
        ><el-button @click="back">Back to Device</el-button></el-empty
      >
    </LoadingBg>
  </div>
</template>
<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import {
  ArrowLeft,
  ArrowRight,
  Connection,
  CircleCheckFilled,
  WarningFilled,
  Clock,
} from '@element-plus/icons-vue'
import { useDeviceCenter } from '@/composables/useDeviceCenter'
import { DATA_STALE_AFTER_MS, metricFor, normalizeUnit, qualityLabel } from '@/utils/deviceCenter'
import { isDefaultDisplay, isEnumPoint, isMonitorVisible } from '@/utils/pointEnum'
import { formatDeviceSample } from '@/utils/deviceDetail'
import InstanceValueMonitoring from '@/components/device/InstanceValueMonitoring.vue'
import FormDialog from '@/components/dialog/FormDialog.vue'
import LoadingBg from '@/components/common/LoadingBg.vue'
import DeviceGlyph from './components/DeviceGlyph.vue'
import DeviceMonitor from './components/DeviceMonitor.vue'
import DeviceAlarms from './components/DeviceAlarms.vue'
import DeviceProperties from './components/DeviceProperties.vue'
import DeviceActionPanel from './components/DeviceActionPanel.vue'
import { useUserStore } from '@/stores/user'
import { normalizeRoleName, resolvePermissionAllowed } from '@/utils/rolePermission'
import type { DeviceProperty } from '@/types/deviceCenter'
import { getDeviceProperties } from '@/api/deviceCenter'
import {
  hybridPreviewMetrics,
  hybridPreviewProperties,
  hybridPreviewTimestamp,
} from '@/utils/deviceDetailPreview'

const route = useRoute()
const router = useRouter()
const { overview, products, snapshots, loading, error, now, sampleMode } = useDeviceCenter()
const activeTab = ref('overview')
const FEATURED_LIMIT = 3
const userStore = useUserStore()
/** Device commands follow the same role gate as configuration operations. */
const canControl = computed(() =>
  resolvePermissionAllowed('engineer', normalizeRoleName(userStore.userInfo?.role?.name_en)),
)
const channelDialogRef = ref<InstanceType<typeof FormDialog> | null>(null)
const channelsOpen = computed({
  get: () => channelDialogRef.value?.dialogVisible ?? false,
  set: (visible: boolean) => {
    if (channelDialogRef.value) channelDialogRef.value.dialogVisible = visible
  },
})
const device = computed(() =>
  overview.value.devices.find((item) => item.instance_id === Number(route.params.instanceId)),
)
const sampleQualityHint = computed(() => {
  const descriptions = {
    fresh: 'Key readings are within the data freshness window.',
    stale: `At least one key reading is more than ${DATA_STALE_AFTER_MS / 1000} seconds old. The timestamp shows the oldest available key reading. This describes data freshness, not an equipment fault.`,
    partial: 'Some key readings are unavailable. Available readings are still shown.',
    unverified: 'The sampling time is missing or invalid, so data freshness cannot be confirmed.',
    missing: 'No key readings are available.',
    disconnected: 'The live data connection is unavailable. Device connection is shown separately.',
  }
  return descriptions[device.value?.quality ?? 'missing']
})
/** Hybrid has no product points yet, so sample mode uses its curated preview model. */
const useMock = computed(() => device.value?.kind === 'hybrid' && sampleMode.value)
const properties = ref<DeviceProperty[]>([])
const propertyLoading = ref(false)
const propertyError = ref(false)
const displayProperties = computed(() =>
  useMock.value ? hybridPreviewProperties : properties.value,
)
watch(
  [() => device.value?.instance_id, useMock, () => activeTab.value === 'information'],
  async ([id, mock, showInfo], _, onCleanup) => {
    properties.value = []
    propertyError.value = false
    propertyLoading.value = false
    if (!id || mock || !showInfo) return
    let cancelled = false
    onCleanup(() => {
      cancelled = true
    })
    propertyLoading.value = true
    try {
      const result = await getDeviceProperties(id)
      if (!cancelled) properties.value = result
    } catch {
      if (!cancelled) propertyError.value = true
    } finally {
      if (!cancelled) propertyLoading.value = false
    }
  },
  { immediate: true },
)
const points = computed(() =>
  device.value
    ? (products.value[device.value.product_name]?.measurements ?? []).filter((point) =>
        isMonitorVisible(point.attr),
      )
    : [],
)
const metrics = computed(() =>
  points.value.map((point) =>
    metricFor(point, snapshots.value[Number(route.params.instanceId)], now.value),
  ),
)
const activeMetrics = computed(() => (useMock.value ? hybridPreviewMetrics : metrics.value))
// Monitoring tiles retain the point's unit even when the live value is missing.
const monitorMetrics = computed(() => {
  if (useMock.value) return activeMetrics.value
  const units = new Map(
    points.value.map((point) => [point.measurement_id, normalizeUnit(point.unit)]),
  )
  return activeMetrics.value.map((metric) => ({
    ...metric,
    unit: units.get(metric.id) ?? metric.unit,
  }))
})
const featuredIds = computed(() => {
  if (useMock.value)
    return ['PV Input Power', 'Inverter AC Output Power', 'Battery Power'].flatMap((name) => {
      const metric = monitorMetrics.value.find((item) => item.name === name)
      return metric ? [metric.id] : []
    })
  const marked = points.value
    .filter((point) => !isEnumPoint(point) && isDefaultDisplay(point.attr))
    .map((point) => point.measurement_id)
  if (marked.length) return marked.slice(0, FEATURED_LIMIT)
  return device.value?.metrics.slice(0, FEATURED_LIMIT).map((metric) => metric.id) ?? []
})
const monitorDimmed = computed(() => {
  const current = device.value
  if (!current || useMock.value) return false
  return current.connectionState.status === 'disconnected' || current.quality === 'stale'
})
const related = computed(() =>
  overview.value.devices.filter((item) => device.value?.relatedIds.includes(item.instance_id)),
)
watch(
  () => route.params.instanceId,
  () => {
    activeTab.value = 'overview'
    channelsOpen.value = false
  },
)
function back() {
  void router.push({
    path: '/devices',
    query: { view: route.query.view === 'topology' ? 'topology' : 'list' },
  })
}
function openRelated(instanceId: number) {
  void router.push({ name: 'deviceDetail', params: { instanceId }, query: route.query })
}
</script>
<style scoped lang="scss">
.device-detail {
  height: 100%;
  overflow: hidden;
  color: var(--vt-text-primary);
  &__layout {
    flex: 1;
    min-height: 0;
    > :deep(.el-alert) {
      flex-shrink: 0;
    }
  }
  h1,
  h2,
  h3,
  dl,
  dd {
    margin: 0;
  }
  &__back {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: 0.36rem;
    height: 0.36rem;
    min-width: 32px;
    min-height: 32px;
    padding: 0;
    border: 0;
    border-radius: var(--vt-radius-sm);
    background: transparent;
    color: var(--vt-text-secondary);
    font-size: 0.22rem;
    cursor: pointer;
    &:hover {
      color: var(--vt-text-primary);
      background: var(--vt-bg-muted);
    }
    &:focus-visible {
      outline: 2px solid var(--vt-color-primary);
      outline-offset: 2px;
    }
  }
  &__sample small.device-detail__quality.is-stale {
    color: var(--vt-color-warning);
  }
  &__quality {
    cursor: help;
    &:focus-visible {
      outline: 1px solid var(--vt-color-primary);
      outline-offset: 2px;
    }
  }
  &__header {
    display: flex;
    flex-shrink: 0;
    justify-content: space-between;
    align-items: center;
    gap: 0.2rem;
    flex-wrap: wrap;
    margin: 0 0 0.12rem;
  }
  &__identity {
    display: flex;
    align-items: center;
    gap: 0.16rem;
    min-width: 0;
    :deep(.device-glyph) {
      width: 0.7rem;
      height: 0.7rem;
      padding: 0.06rem;
      background: transparent;
    }
    h1 {
      font-size: 0.24rem;
      font-weight: 600;
      overflow-wrap: anywhere;
    }
    > div > span {
      display: block;
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-sm);
      margin-top: 0.08rem;
    }
  }
  &__meta {
    display: flex;
    flex-wrap: wrap;
    align-items: stretch;
    gap: 0.16rem;
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-sm);
    > div {
      display: flex;
      align-items: center;
      gap: 0.12rem;
      padding: 0.12rem 0.18rem;
      background: var(--vt-bg-glass);
      border: 0.01rem solid var(--vt-border-color);
      border-radius: var(--vt-radius-sm);
    }
    small {
      display: block;
      font-size: var(--vt-font-size-xs);
      color: var(--vt-text-secondary);
    }
    strong {
      display: block;
      font-weight: 500;
      color: var(--vt-text-primary);
      margin-top: 0.04rem;
    }
    .el-icon {
      font-size: 0.22rem;
    }
    .is-connected .el-icon,
    .is-connected strong {
      color: var(--vt-color-success);
    }
    .is-disconnected .el-icon,
    .is-disconnected strong {
      color: var(--vt-color-danger);
    }
    .is-partial .el-icon,
    .is-partial strong {
      color: var(--vt-color-warning);
    }
  }
  .is-success {
    color: var(--vt-color-success);
  }
  .is-error {
    color: var(--vt-color-danger);
  }
  &__tabs {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    min-width: 0;
    :deep(.el-tabs__header) {
      flex-shrink: 0;
      margin-bottom: 0.2rem;
    }
    :deep(.el-tabs__content) {
      flex: 1;
      min-height: 0;
      overflow: hidden;
    }
    :deep(.el-tab-pane) {
      height: 100%;
      min-height: 0;
    }
    :deep(.device-detail__information) {
      overflow-y: auto;
    }
  }
  &__muted {
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-sm);
  }
  &__channels {
    height: min(70vh, 720px);
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 0.16rem;
    > .el-alert {
      flex-shrink: 0;
    }
    > .instance-monitoring {
      flex: 1;
      height: auto;
    }
  }
  &__related-name {
    max-width: 2.4rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  &__related {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    flex-shrink: 0;
    max-height: 1.12rem;
    overflow-y: auto;
    gap: 0.08rem 0.16rem;
    margin: 0 0 0.16rem;
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-xs);
    .el-button {
      margin: 0;
      height: auto;
      padding: 0.06rem 0.1rem;
      border: 0.01rem solid var(--vt-border-color);
      background: var(--vt-bg-glass);
      max-width: 100%;
      :deep(.device-glyph) {
        width: 0.32rem;
        height: 0.32rem;
        padding: 0;
        background: transparent;
        margin-right: 0.08rem;
      }
    }
    .el-icon {
      margin-left: 0.06rem;
    }
  }
}
</style>
