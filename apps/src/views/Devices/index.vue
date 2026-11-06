<template>
  <div class="voltage-class device-center vt-page-shell">
    <LoadingBg :loading="loading">
      <div class="device-center__mode-bar" role="tablist" aria-label="Device overview views">
        <el-radio-group v-model="view" size="small" class="device-center__mode-switch">
          <el-radio-button value="list">
            <span class="device-center__mode-option">
              <el-icon aria-hidden="true"><List /></el-icon>
              Device list
            </span>
          </el-radio-button>
          <el-radio-button value="topology">
            <span class="device-center__mode-option">
              <el-icon aria-hidden="true"><Connection /></el-icon>
              Topology view
            </span>
          </el-radio-button>
        </el-radio-group>
      </div>
      <el-alert
        v-if="error"
        :title="error"
        type="error"
        show-icon
        :closable="false"
        class="device-center__alert"
      />
      <el-alert
        v-else-if="warning"
        :title="warning"
        type="warning"
        show-icon
        :closable="false"
        class="device-center__alert"
      />
      <div class="device-center__toolbar vt-toolbar">
        <div class="device-center__toolbar-left vt-toolbar__left" ref="toolbarLeftRef">
          <el-form
            :model="filterDraft"
            :inline="true"
            class="device-center__toolbar-form vt-toolbar-form"
            @submit.prevent="applySearch"
          >
            <el-form-item label="Keyword:">
              <el-input
                v-model="filterDraft.keyword"
                clearable
                placeholder="Search devices or attached PV"
                class="device-center__keyword-input"
                @keyup.enter="applySearch"
              />
            </el-form-item>
            <el-form-item label="Device type:">
              <el-select
                v-model="filterDraft.type"
                fit-input-width
                clearable
                placeholder="Please select device type"
                :append-to="toolbarLeftRef"
                class="device-center__type-select"
              >
                <el-option
                  v-for="item in types"
                  :key="item.kind"
                  :label="`${item.label} (${item.count})`"
                  :value="item.kind"
                />
              </el-select>
            </el-form-item>
            <el-form-item label="Connection:">
              <el-select
                v-model="filterDraft.connection"
                fit-input-width
                clearable
                placeholder="Please select connection"
                :append-to="toolbarLeftRef"
                class="device-center__connection-select"
              >
                <el-option label="Online" value="online" />
                <el-option label="Offline" value="offline" />
                <el-option label="Disconnected" value="disconnected" />
              </el-select>
            </el-form-item>
          </el-form>
        </div>
        <div class="device-center__toolbar-right vt-toolbar__right">
          <IconButton
            type="warning"
            :icon="tableRefreshIcon"
            text="Reload"
            custom-class="device-center__toolbar-btn"
            @click="reloadFilters"
          />
          <IconButton
            type="primary"
            :icon="tableSearchIcon"
            text="Search"
            custom-class="device-center__toolbar-btn"
            @click="applySearch"
          />
        </div>
      </div>
      <div class="device-center__workspace" :class="{ 'has-selection': !!selected }">
        <div class="device-center__primary">
          <div v-if="view === 'list'" class="device-center__table vt-table-shell">
            <el-table
              :data="pagedDevices"
              row-key="instance_id"
              table-layout="fixed"
              align="left"
              class="device-center__table-content vt-table-content"
              :row-class-name="rowClass"
              @row-click="selectRow"
            >
                <el-table-column
                  type="expand"
                  width="42"
                  class-name="device-center__expand-column"
                  :expandable="(row: DeviceOverview) => row.attachments.length > 0"
                >
                  <template #default="{ row }">
                    <div class="device-center__pv-list">
                      <div
                        v-for="pv in row.attachments"
                        :key="pv.instance_id"
                        class="device-center__pv"
                      >
                        <div class="device-center__identity device-center__identity--static">
                          <DeviceGlyph kind="pv" />
                          <span>
                            <strong>{{ pv.instance_name }}</strong>
                            <small>{{ attachmentTypeLabel(pv) }} · #{{ pv.instance_id }}</small>
                          </span>
                        </div>
                        <div class="device-center__metrics">
                          <span
                            v-for="metric in pv.metrics.slice(0, 2)"
                            :key="metric.id"
                            :class="{ 'is-muted': metric.quality !== 'fresh' }"
                            >{{ metric.name }} <strong>{{ metric.value }}</strong> {{ metric.unit
                            }}<small v-if="metric.quality !== 'fresh'">
                              · {{ qualityLabel(metric.quality) }}</small
                            ></span
                          >
                          <span v-if="!pv.metrics.length" class="is-muted">No overview points</span>
                        </div>
                      </div>
                    </div>
                  </template>
                </el-table-column>
                <el-table-column
                  label="Device / type"
                  min-width="240"
                  class-name="device-center__col-multiline"
                  label-class-name="device-center__col-multiline"
                  ><template #default="{ row }"
                    ><button
                      type="button"
                      class="device-center__identity"
                      @click.stop="selectedId = row.instance_id"
                    >
                      <DeviceGlyph :kind="row.kind" /><span
                        ><strong>{{ row.instance_name }}</strong
                        ><small>{{ row.typeLabel }} · #{{ row.instance_id }}</small></span
                      >
                    </button></template
                  ></el-table-column
                >
                <el-table-column label="Connection" min-width="130"
                  ><template #default="{ row }"
                    ><span
                      class="device-center__connection"
                      :class="`device-center__connection--${row.connectionState.status}`"
                      ><i />{{ row.connectionState.text }}</span
                    ></template
                  ></el-table-column
                >
                <el-table-column
                  label="Key data"
                  min-width="255"
                  class-name="device-center__col-multiline"
                  label-class-name="device-center__col-multiline"
                  ><template #default="{ row }"
                    ><div class="device-center__metrics">
                      <span
                        v-for="metric in row.metrics.slice(0, 2)"
                        :key="metric.id"
                        :class="{ 'is-muted': metric.quality !== 'fresh' }"
                        >{{ metric.name }} <strong>{{ metric.value }}</strong>
                        {{ metric.unit }}</span
                      ><span v-if="!row.metrics.length" class="is-muted">No overview points</span>
                    </div></template
                  ></el-table-column
                >
                <el-table-column label="Last updated" min-width="140"
                  ><template #default="{ row }"
                    ><el-tooltip
                      :content="
                        row.updatedAt
                          ? new Date(row.updatedAt).toLocaleString()
                          : 'Source timestamp unavailable'
                      "
                      placement="top"
                      ><span class="device-center__time">{{
                        relativeTime(row.updatedAt)
                      }}</span></el-tooltip
                    ></template
                  ></el-table-column
                >
                <el-table-column label="Operation" min-width="120" fixed="right">
                  <template #default="{ row }">
                    <div class="device-center__operation">
                      <div
                        class="device-center__operation-item"
                        role="button"
                        tabindex="0"
                        :aria-label="`View ${row.instance_name} summary`"
                        @click.stop="selectedId = row.instance_id"
                        @keyup.enter.stop="selectedId = row.instance_id"
                      >
                        <img :src="tableSearchIcon" alt="" />
                        <span class="device-center__operation-text">Detail</span>
                      </div>
                    </div>
                  </template>
                </el-table-column>
                <template #empty
                  ><el-empty
                    :description="
                      error
                        ? 'Devices could not be loaded'
                        : devices.length
                          ? 'No matching devices'
                          : loading
                            ? 'Loading devices…'
                            : 'No devices in the saved station topology'
                    "
                /></template>
            </el-table>
            <div id="device-center-pagination-anchor" class="device-center__pagination vt-pagination">
              <el-pagination
                v-model:current-page="page"
                v-model:page-size="pageSize"
                :total="filtered.length"
                :page-sizes="[10, 20, 50]"
                layout="total, sizes, prev, pager, next"
                :teleported="false"
                append-size-to="#device-center-pagination-anchor"
              />
            </div>
          </div>
          <DeviceTopology
            v-else
            class="device-center__topology"
            :devices="devices"
            :relations="overview.relations"
            :selected-id="selectedId"
            :matching-ids="filtered.map((d) => d.instance_id)"
            @select="selectedId = $event"
          />
        </div>
        <DeviceSummary
          v-if="selected"
          :device="selected"
          :devices="devices"
          @close="selectedId = null"
          @select="selectedId = $event"
        />
      </div>
    </LoadingBg>
  </div>
</template>

<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import { List, Connection } from '@element-plus/icons-vue'
import type { TableColumnCtx } from 'element-plus'
import tableRefreshIcon from '@/assets/icons/table-refresh.svg'
import tableSearchIcon from '@/assets/icons/table-search.svg'
import { useDeviceCenter } from '@/composables/useDeviceCenter'
import {
  DEVICE_TYPES,
  deviceKind,
  isPvGroup,
  matchesDevice,
  qualityLabel,
} from '@/utils/deviceCenter'
import type { DeviceInstance, DeviceOverview } from '@/types/deviceCenter'
import LoadingBg from '@/components/common/LoadingBg.vue'
import IconButton from '@/components/common/IconButton.vue'
import DeviceGlyph from './components/DeviceGlyph.vue'
import DeviceSummary from './components/DeviceSummary.vue'
import DeviceTopology from './components/DeviceTopology.vue'

const route = useRoute()
const toolbarLeftRef = ref<HTMLElement | null>(null)
const { overview, loading, error, warning, now, refresh } = useDeviceCenter()
const devices = computed(() => overview.value.devices)
const view = ref<'list' | 'topology'>(route.query.view === 'topology' ? 'topology' : 'list')
const search = ref('')
const type = ref<string | null>(null)
const connection = ref<'online' | 'offline' | 'disconnected' | null>(null)
const filterDraft = reactive<{
  keyword: string
  type: string | null
  connection: 'online' | 'offline' | 'disconnected' | null
}>({
  keyword: '',
  type: null,
  connection: null,
})
function applySearch() {
  search.value = filterDraft.keyword.trim()
  type.value = filterDraft.type
  connection.value = filterDraft.connection
  page.value = 1
}
function reloadFilters() {
  filterDraft.keyword = ''
  filterDraft.type = null
  filterDraft.connection = null
  search.value = ''
  type.value = null
  connection.value = null
  page.value = 1
  void refresh()
}
const page = ref(1)
const pageSize = ref(20)
const selectedId = ref<number | null>(null)
const selected = computed(() => devices.value.find((d) => d.instance_id === selectedId.value))
const types = computed(() =>
  [...new Set(devices.value.map((d) => d.kind))].map((kind) => ({
    kind,
    label: devices.value.find((d) => d.kind === kind)!.typeLabel,
    count: devices.value.filter((d) => d.kind === kind).length,
  })),
)
const filtered = computed(() =>
  devices.value.filter(
    (d) =>
      matchesDevice(d, search.value) &&
      (type.value === null || d.kind === type.value) &&
      (connection.value === null || d.connectionState.status === connection.value),
  ),
)
const pagedDevices = computed(() =>
  filtered.value.slice((page.value - 1) * pageSize.value, page.value * pageSize.value),
)
watch([search, type, connection, pageSize], () => {
  page.value = 1
})
watch(
  () => filtered.value.length,
  (count) => {
    page.value = Math.min(page.value, Math.max(1, Math.ceil(count / pageSize.value)))
  },
)
function attachmentTypeLabel(attachment: DeviceInstance) {
  if (isPvGroup(attachment.product_name)) return 'PV group'
  const kind = deviceKind(attachment.product_name)
  return kind === 'other' ? attachment.product_name : DEVICE_TYPES[kind]
}
function rowClass({ row }: { row: DeviceOverview }) {
  return [
    row.instance_id === selectedId.value ? 'device-center__selected-row' : '',
    !row.attachments.length ? 'device-center__no-pv' : '',
  ].join(' ')
}
function selectRow(row: DeviceOverview, column: TableColumnCtx<DeviceOverview>) {
  if (column.type !== 'expand') selectedId.value = row.instance_id
}
function relativeTime(timestamp: number | null) {
  if (!timestamp) return 'Unavailable'
  const seconds = Math.round((now.value - timestamp) / 1000)
  if (seconds < -5) return 'Clock mismatch'
  if (seconds < 5) return 'Just now'
  if (seconds < 60) return `${seconds}s ago`
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m ago`
  if (seconds < 86400) return `${Math.floor(seconds / 3600)}h ago`
  return new Date(timestamp).toLocaleDateString()
}
</script>

<style scoped lang="scss">
.device-center {
  height: 100%;
  min-height: 0;
  color: var(--vt-text-primary);

  &__mode-bar {
    flex-shrink: 0;
    padding-bottom: var(--vt-space-4);
    border-bottom: 0.01rem solid var(--vt-border-color-soft);
  }

  &__mode-option {
    display: inline-flex;
    align-items: center;
    gap: 0.06rem;
  }

  &__mode-switch {
    :deep(.el-radio-button__inner) {
      display: inline-flex;
      align-items: center;
      min-width: 1.2rem;
    }
  }

  &__alert {
    flex-shrink: 0;
    margin-top: var(--vt-space-3);
  }

  &__toolbar {
    flex-shrink: 0;
    padding-bottom: var(--vt-space-3);
  }

  &__toolbar-left {
    position: relative;
    flex: 1;
    min-width: 0;
  }

  &__keyword-input {
    width: 2.6rem;
  }

  &__type-select {
    width: 2.1rem;
  }

  &__connection-select {
    width: 2.2rem;
  }

  :deep(.device-center__toolbar-form.el-form--inline .el-form-item) {
    margin-bottom: 0;
  }

  &__workspace {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--vt-space-4);

    &.has-selection {
      grid-template-columns: minmax(0, 1fr) 3.3rem;
    }
  }

  &__primary {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  &__table {
    flex: 1;
    min-height: 0;
    width: 100%;
    display: flex;
    flex-direction: column;
  }

  &__topology {
    flex: 1;
    min-height: 0;
  }

  &__table-content {
    flex: 1;
    min-height: 0;
    width: 100%;
    overflow-y: auto;
    :deep(.el-table__row) {
      cursor: pointer;
    }
    :deep(.device-center__selected-row) {
      background: color-mix(in srgb, var(--vt-color-primary) 10%, transparent);
    }
    :deep(.device-center__no-pv .el-table__expand-icon) {
      visibility: hidden;
    }
    :deep(.el-table__expanded-cell) {
      padding: 0;
      background: var(--vt-bg-glass);
    }
    :deep(td.device-center__col-multiline),
    :deep(th.device-center__col-multiline) {
      height: auto;
    }
    :deep(td.device-center__col-multiline .cell) {
      height: auto;
      min-height: var(--vt-table-cell-inner-height);
      max-height: none;
      white-space: normal;
      line-height: var(--vt-line-height-normal);
      overflow: visible;
    }
    :deep(.device-center__operation) {
      display: flex;
      align-items: center;
      gap: 0.2rem;
    }
    :deep(.device-center__operation-item) {
      display: inline-flex;
      align-items: center;
    }
  }
  &__identity {
    display: flex;
    align-items: center;
    gap: 0.12rem;
    padding: 0;
    border: 0;
    color: inherit;
    background: transparent;
    text-align: left;
    font: inherit;
    cursor: pointer;
    min-width: 0;
    &--static {
      cursor: default;
      flex-shrink: 0;
      min-width: 2rem;
      max-width: 2.4rem;
    }
    strong {
      display: block;
      font-weight: 600;
      overflow-wrap: anywhere;
    }
    small {
      display: block;
      margin-top: 0.03rem;
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-xs);
    }
  }
  &__metrics {
    display: flex;
    flex-direction: column;
    gap: 0.04rem;
    span {
      font-size: var(--vt-font-size-xs);
    }
    strong {
      margin-left: 0.06rem;
      font-weight: 600;
      font-variant-numeric: tabular-nums;
    }
  }
  .is-muted {
    color: var(--vt-text-secondary);
  }
  &__connection {
    display: inline-flex;
    align-items: center;
    gap: 0.06rem;
    font-size: var(--vt-font-size-xs);
    color: var(--vt-text-secondary);
    i {
      width: 0.06rem;
      height: 0.06rem;
      background: currentColor;
      border-radius: 50%;
    }
    &--online {
      color: var(--vt-color-success);
    }
    &--offline {
      color: var(--vt-text-secondary);
    }
    &--disconnected {
      color: var(--vt-color-warning);
    }
  }
  &__time {
    font-size: var(--vt-font-size-xs);
    color: var(--vt-text-secondary);
  }
  &__pv-list {
    padding: 0.04rem 0.24rem 0.04rem 0.65rem;
  }
  &__pv {
    display: flex;
    align-items: center;
    gap: 0.16rem;
    padding: 0.12rem 0 0.12rem 0.16rem;
    border-left: 0.02rem solid var(--vt-border-color-strong);
    .device-center__metrics {
      flex: 1;
      min-width: 0;
    }
  }
  &__pagination {
    position: relative;
    display: flex;
    justify-content: flex-end;
    padding: 0.2rem 0;
    border-top: 0.01rem solid var(--vt-border-color-soft);
  }
}
@media (max-width: 1100px) {
  .device-center {
    overflow-y: auto;
    &__workspace {
      min-height: 4.5rem;
      &.has-selection {
        grid-template-columns: minmax(0, 1fr) 3rem;
      }
    }
  }
}
@media (max-width: 760px) {
  .device-center {
    &__workspace.has-selection {
      grid-template-columns: minmax(0, 1fr);
      overflow-y: auto;
    }
    &__toolbar-left {
      width: 100%;
    }
    &__keyword-input {
      width: 100%;
    }
  }
}
</style>
