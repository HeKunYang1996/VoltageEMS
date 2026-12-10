<template>
  <div class="voltage-class device-center vt-page-shell">
    <LoadingBg :loading="loading">
      <el-alert
        v-if="error"
        :title="error"
        type="error"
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
                placeholder="Search devices"
                class="device-center__keyword-input"
                @keyup.enter="applySearch"
              />
            </el-form-item>
            <el-form-item label="Device type:">
              <el-select
                v-model="filterDraft.type"
                fit-input-width
                clearable
                multiple
                collapse-tags
                collapse-tags-tooltip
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
                <el-option label="Connected" value="connected" />
                <el-option label="Partially connected" value="partial" />
                <el-option label="Disconnected" value="disconnected" />
              </el-select>
            </el-form-item>
          </el-form>
        </div>
        <div class="device-center__toolbar-right vt-toolbar__right">
          <div class="device-center__view-toggle" role="tablist" aria-label="Device overview views">
            <button
              type="button"
              role="tab"
              class="device-center__view-toggle-btn"
              :class="{ 'is-active': view === 'list' }"
              :aria-selected="view === 'list'"
              @click="view = 'list'"
            >
              <el-icon aria-hidden="true"><List /></el-icon>
              <span>Device list</span>
            </button>
            <button
              type="button"
              role="tab"
              class="device-center__view-toggle-btn"
              :class="{ 'is-active': view === 'topology' }"
              :aria-selected="view === 'topology'"
              @click="view = 'topology'"
            >
              <el-icon aria-hidden="true"><Connection /></el-icon>
              <span>Topology view</span>
            </button>
          </div>
          <span class="device-center__toolbar-divider" aria-hidden="true"></span>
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
      <div class="device-center__workspace">
        <div class="device-center__primary">
          <div v-if="view === 'list'" class="device-center__table vt-table-shell">
            <el-table
              v-table-overflow
              height="100%"
              :data="pagedDevices"
              row-key="instance_id"
              table-layout="fixed"
              align="left"
              class="device-center__table-content vt-table-content"
            >
              <el-table-column
                label="Device / type"
                min-width="193"
                class-name="device-center__col-multiline"
                label-class-name="device-center__col-multiline"
                ><template #default="{ row }"
                  ><div class="device-center__identity device-center__identity--static">
                    <DeviceGlyph :kind="row.kind" :product-name="row.product_name" /><span
                      ><strong>{{ row.instance_name }}</strong
                      ><small>{{ row.typeLabel }} · #{{ row.instance_id }}</small></span
                    >
                  </div></template
                ></el-table-column
              >
              <el-table-column label="Connection" min-width="105"
                ><template #default="{ row }"
                  ><span
                    class="device-center__connection"
                    :class="`device-center__connection--${row.connectionState.status}`"
                    ><i aria-hidden="true" />{{ row.connectionState.text }}</span
                  ></template
                ></el-table-column
              >
              <el-table-column
                label="Key data"
                min-width="291"
                class-name="device-center__col-multiline"
                label-class-name="device-center__col-multiline"
                ><template #default="{ row }"
                  ><div class="device-center__metrics">
                    <div
                      v-for="metric in row.metrics.slice(0, 3)"
                      :key="metric.id"
                      class="device-center__metric"
                      :class="{ 'is-muted': !metric.available }"
                    >
                      <span class="device-center__metric-label">{{ metric.name }}</span>
                      <div class="device-center__metric-reading">
                        <strong>{{ metric.value }}</strong
                        ><small v-if="metric.unit">{{ metric.unit }}</small>
                      </div>
                    </div>
                    <span v-if="!row.metrics.length" class="is-muted">No overview points</span>
                  </div></template
                ></el-table-column
              >
              <el-table-column label="Last updated" min-width="154">
                <template #default="{ row }">
                  <span v-if="!row.updatedAt" class="device-center__time is-missing">No data</span>
                  <span
                    v-else
                    class="device-center__time"
                    :class="{ 'is-stale': row.quality === 'stale' }"
                    :title="new Date(row.updatedAt).toLocaleString()"
                    >{{ formatSampleClock(row.updatedAt, now)
                    }}<em v-if="row.quality === 'stale'">Outdated</em></span
                  >
                </template>
              </el-table-column>
              <el-table-column
                label="Operation"
                min-width="97"
                fixed="right"
                class-name="device-center__col-operation"
                label-class-name="device-center__col-operation"
              >
                <template #default="{ row }">
                  <div class="device-center__operation">
                    <div
                      class="device-center__operation-item"
                      role="button"
                      tabindex="0"
                      :aria-label="`View ${row.instance_name} summary`"
                      @click.stop="openDeviceDetail(row.instance_id)"
                      @keyup.enter.stop="openDeviceDetail(row.instance_id)"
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
            <div
              id="device-center-pagination-anchor"
              class="device-center__pagination vt-pagination"
            >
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
            :devices="overview.topologyDevices"
            :relations="overview.topologyRelations"
            :matching-ids="topologyMatchingIds"
            @detail="openDeviceDetail"
          />
        </div>
      </div>
    </LoadingBg>
  </div>
</template>

<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { List, Connection } from '@element-plus/icons-vue'
import tableRefreshIcon from '@/assets/icons/table-refresh.svg'
import tableSearchIcon from '@/assets/icons/table-search.svg'
import { useDeviceCenter } from '@/composables/useDeviceCenter'
import { formatSampleClock, matchesDevice } from '@/utils/deviceCenter'
import type { DeviceOverview } from '@/types/deviceCenter'
import LoadingBg from '@/components/common/LoadingBg.vue'
import IconButton from '@/components/common/IconButton.vue'
import DeviceGlyph from './components/DeviceGlyph.vue'
import DeviceTopology from './components/DeviceTopology.vue'

const route = useRoute()
const router = useRouter()
const toolbarLeftRef = ref<HTMLElement | null>(null)
const { overview, loading, error, refresh, now } = useDeviceCenter()
const devices = computed(() => overview.value.devices)
const view = ref<'list' | 'topology'>(route.query.view === 'topology' ? 'topology' : 'list')
type ConnectionFilter = 'connected' | 'disconnected' | 'partial'
const initialConnection = (['connected', 'disconnected', 'partial'] as const).find(
  (status) => status === route.query.connection,
) as ConnectionFilter | undefined
/** `?type=battery` or `?type=battery,pcs` (device kinds). */
const initialType =
  typeof route.query.type === 'string' ? route.query.type.split(',').filter(Boolean) : []
const search = ref('')
const type = ref<string[]>(initialType)
const connection = ref<ConnectionFilter | null>(initialConnection ?? null)
const filterDraft = reactive<{
  keyword: string
  type: string[]
  connection: ConnectionFilter | null
}>({
  keyword: '',
  type: [...initialType],
  connection: initialConnection ?? null,
})
function applySearch() {
  search.value = filterDraft.keyword.trim()
  type.value = [...filterDraft.type]
  connection.value = filterDraft.connection
  page.value = 1
}
function reloadFilters() {
  filterDraft.keyword = ''
  filterDraft.type = []
  filterDraft.connection = null
  search.value = ''
  type.value = []
  connection.value = null
  page.value = 1
  void refresh()
}
const page = ref(1)
const pageSize = ref(20)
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
      (!type.value.length || type.value.includes(d.kind)) &&
      (connection.value === null || d.connectionState.status === connection.value),
  ),
)
const topologyMatchingIds = computed(() => filtered.value.map((device) => device.instance_id))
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
function openDeviceDetail(instanceId: number) {
  void router.push({ name: 'deviceDetail', params: { instanceId }, query: { view: view.value } })
}
</script>

<style scoped lang="scss">
.device-center {
  height: 100%;
  min-height: 0;
  color: var(--vt-text-primary);

  &__toolbar-divider {
    width: 0.01rem;
    height: 0.2rem;
    margin: 0 0.04rem;
    background: var(--vt-border-color-soft);
  }

  &__view-toggle {
    display: inline-flex;
    align-items: center;
    gap: 0.02rem;
    padding: 0.03rem;
    border-radius: var(--vt-radius-md);
    background: var(--vt-bg-muted);
    border: 0.01rem solid var(--vt-border-color-soft);
  }

  &__view-toggle-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 0.06rem;
    height: 0.28rem;
    padding: 0 0.12rem;
    border: 0;
    border-radius: calc(var(--vt-radius-md) - 0.02rem);
    background: transparent;
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-xs);
    font-family: var(--vt-font-family-base);
    white-space: nowrap;
    cursor: pointer;
    transition:
      background 0.15s ease,
      color 0.15s ease,
      box-shadow 0.15s ease;

    .el-icon {
      font-size: 0.16rem;
    }

    span {
      font-weight: 500;
    }

    &:hover:not(.is-active) {
      color: var(--vt-text-primary);
      background: color-mix(in srgb, var(--vt-bg-page) 55%, transparent);
    }

    &.is-active {
      color: var(--vt-color-primary);
      background: var(--vt-bg-page);
      box-shadow: 0 0.01rem 0.04rem color-mix(in srgb, var(--vt-color-primary) 25%, transparent);
    }
  }

  &__alert {
    flex-shrink: 0;
    margin-top: var(--vt-space-3);
  }

  &__toolbar {
    flex-shrink: 0;
  }

  &__toolbar-right {
    align-items: center;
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
    width: 2.4rem;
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
    display: flex;
    flex-direction: column;
    min-width: 0;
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

    --el-table-bg-color: transparent;
    --vt-table-row-hover-bg: #162b4b;
    --el-table-border-color: rgba(148, 166, 197, 0.14);

    :deep(.el-table__header th.el-table__cell) {
      color: var(--vt-text-secondary);
    }

    :deep(.el-table__header th.device-center__col-operation),
    :deep(.el-table__body td.device-center__col-operation) {
      background-color: var(--vt-table-fixed-bg);
      border-inline-start: 1px solid var(--el-table-border-color);
    }

    :deep(.el-table__body td.el-table__cell) {
      border-bottom-color: var(--el-table-border-color);
    }

    :deep(.el-table__body .el-table__row:hover td.device-center__col-operation),
    :deep(.el-table__body .el-table__row.hover-row td.device-center__col-operation) {
      background-color: #1e3558;
    }

    :deep(.el-table__inner-wrapper::before) {
      background-color: var(--el-table-border-color);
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
      min-width: 0;
      max-width: 2.4rem;
    }
    :deep(.device-glyph) {
      width: 0.46rem;
      height: 0.46rem;
    }
    :deep(.device-glyph .el-icon) {
      font-size: 0.28rem;
    }
    strong {
      display: block;
      font-size: 0.16rem;
      font-weight: 600;
      overflow-wrap: anywhere;
    }
    small {
      display: block;
      margin-top: 0.03rem;
      color: var(--vt-text-secondary);
      font-size: 0.13rem;
    }
  }
  &__metrics {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 0.12rem;
    width: 100%;
    padding: 0.08rem 0;
  }
  &__metric {
    min-width: 0;
    padding-left: 0.1rem;
    border-left: 0.02rem solid color-mix(in srgb, var(--vt-color-chart-pv) 30%, transparent);
  }
  &__metric-label {
    display: block;
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-xs);
    line-height: 1.4;
    overflow-wrap: anywhere;
  }
  &__metric-reading {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 0.04rem;
    margin-top: 0.05rem;
    strong {
      font-size: 0.18rem;
      font-weight: 600;
      line-height: 1.25;
      font-variant-numeric: tabular-nums;
      overflow-wrap: anywhere;
    }
    small {
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-xs);
    }
  }
  &__metric-quality {
    display: block;
    margin-top: 0.03rem;
    color: var(--vt-text-secondary);
    font-size: 0.1rem;
  }
  .is-muted {
    color: var(--vt-text-secondary);
  }
  &__connection {
    display: inline-flex;
    align-items: center;
    gap: 0.06rem;
    padding: 0.03rem 0.08rem;
    border-radius: 999px;
    border: 0.01rem solid color-mix(in srgb, currentColor 35%, transparent);
    background: color-mix(in srgb, currentColor 12%, transparent);
    font-size: var(--vt-font-size-xs);
    line-height: 1.3;
    color: var(--vt-text-secondary);
    i {
      width: 0.07rem;
      height: 0.07rem;
      background: currentColor;
      border-radius: 50%;
    }
    &--connected {
      color: var(--vt-color-success);
    }
    &--partial {
      color: var(--vt-color-warning);
    }
    &--disconnected {
      color: var(--vt-color-danger);
    }
  }
  &__time {
    display: inline-flex;
    align-items: center;
    gap: 0.08rem;
    color: var(--vt-text-primary);
    font-size: var(--vt-font-size-sm);
    font-variant-numeric: tabular-nums;
    em {
      padding: 0.01rem 0.06rem;
      border-radius: var(--vt-radius-sm);
      background: color-mix(in srgb, var(--vt-color-warning) 16%, transparent);
      color: var(--vt-color-warning);
      font-size: var(--vt-font-size-xs);
      font-style: normal;
    }
    &.is-stale {
      color: var(--vt-color-warning);
    }
    &.is-missing {
      color: var(--vt-text-secondary);
    }
  }
  &__pv-list {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 0.08rem 0.24rem;
    padding: 0.04rem 0.24rem 0.04rem 0.65rem;
  }
  &__pv {
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.16rem;
    padding: 0.12rem 0 0.12rem 0.16rem;
    border-left: 0.02rem solid var(--vt-border-color-strong);
    .device-center__identity {
      min-width: 0;
      max-width: 100%;
    }
    .device-center__metrics {
      flex: 1;
      flex-basis: 2.8rem;
      min-width: 0;
    }
  }
  &__pagination {
    /* position / display / justify-content / padding 由 .vt-pagination 提供 */
    border-top: 0.01rem solid var(--vt-border-color-soft);
  }
}
@media (max-width: 1100px) {
  .device-center {
    overflow-y: auto;
    &__workspace {
      min-height: 4.5rem;
    }
  }
}
@media (max-width: 760px) {
  .device-center {
    &__pv-list {
      grid-template-columns: minmax(0, 1fr);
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
