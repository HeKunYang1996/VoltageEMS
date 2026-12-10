<template>
  <div class="device__content">
    <div class="device__tables">
      <!-- 左侧表格 -->
      <div class="device__table device__table--left">
        <h3 class="device__table-title">Telemetry</h3>
        <div class="vtable">
          <div class="vtable__header">
            <div class="vtable__cell vtable__cell--name">Name</div>
            <div class="vtable__cell vtable__cell--value">Value</div>
            <div class="vtable__cell vtable__cell--unit">Unit</div>
            <div class="vtable__cell vtable__cell--time">Update Time</div>
          </div>
          <DynamicScroller
            class="vtable__body"
            :items="leftTableData"
            :min-item-size="rowHeight"
            key-field="pointId"
          >
            <template #default="{ item, index }">
              <DynamicScrollerItem :item="item" :active="true" :index="index">
                <div class="vtable__row">
                  <div class="vtable__cell vtable__cell--name">{{ item.name }}</div>
                  <div class="vtable__cell vtable__cell--value">
                    {{ formatSampleValue(item.value, item.updateTime) }}
                  </div>
                  <div class="vtable__cell vtable__cell--unit">{{ item.unit }}</div>
                  <div class="vtable__cell vtable__cell--time">
                    {{ formatTimestamp(item.updateTime) }}
                  </div>
                </div>
              </DynamicScrollerItem>
            </template>
          </DynamicScroller>
        </div>
      </div>
      <!-- 右侧表格 -->
      <div class="device__table device__table--right">
        <h3 class="device__table-title">Signals</h3>
        <div class="vtable">
          <div class="vtable__header">
            <div class="vtable__cell vtable__cell--name">Name</div>
            <div class="vtable__cell vtable__cell--status">Status</div>
            <div class="vtable__cell vtable__cell--time">Update Time</div>
          </div>
          <DynamicScroller
            class="vtable__body"
            :items="rightTableData"
            :min-item-size="rowHeight"
            key-field="pointId"
          >
            <template #default="{ item, index }">
              <DynamicScrollerItem :item="item" :active="true" :index="index">
                <div class="vtable__row">
                  <div class="vtable__cell vtable__cell--name">{{ item.name }}</div>
                  <div class="vtable__cell vtable__cell--status">
                    {{ formatSampleValue(item.status, item.updateTime) }}
                  </div>
                  <div class="vtable__cell vtable__cell--time">
                    {{ formatTimestamp(item.updateTime) }}
                  </div>
                </div>
              </DynamicScrollerItem>
            </template>
          </DynamicScroller>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, onMounted, onUnmounted } from 'vue'
import type { LeftTableItem, RightTableItem } from '@/types/deviceMonitoring'
import { pxToResponsive } from '@/utils/responsive'
import { formatSampleValue, formatTimestamp } from '@/utils/common'

defineProps<{
  leftTableData: LeftTableItem[]
  rightTableData: RightTableItem[]
}>()

// 行高（与普通表格视觉一致，0.4rem ≈ 40px）
const rowHeight = ref(pxToResponsive(40)) // 使用 px 传递给 RecycleScroller，项目内 100px = 1rem
onMounted(() => {
  window.addEventListener('resize', updateRowHeight)
})
onUnmounted(() => {
  window.removeEventListener('resize', updateRowHeight)
})
function updateRowHeight() {
  rowHeight.value = pxToResponsive(40)
}
</script>

<style scoped lang="scss">
.device__content {
  width: 100%;
  height: 100%;

  .device__tables {
    display: flex;
    flex-direction: row;
    justify-content: space-between;
    width: 100%;
    height: 100%;
    gap: 0.2rem;

    .device__table {
      width: calc((100% - 0.2rem) / 2);
      height: 100%;
      display: flex;
      flex-direction: column;
      min-height: 0;
      .vtable {
        flex: 1;
        min-height: 0;
        height: auto;
      }
    }
  }
}
.device__table-title {
  margin: 0 0 0.12rem;
  color: var(--vt-text-primary);
  font-size: var(--vt-font-size-base);
  font-weight: 500;
}
@media (max-width: 700px) {
  .device__content .device__tables {
    flex-direction: column;
    .device__table {
      width: 100%;
      height: calc((100% - 0.2rem) / 2);
    }
  }
}
</style>
