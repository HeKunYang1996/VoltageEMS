<template>
  <div class="device-properties">
    <el-alert v-if="error" title="Device information unavailable" type="error" :closable="false" />
    <LoadingBg :loading="loading">
      <template v-if="properties.length">
        <p v-if="hasMissingValues" class="device-properties__note">
          <el-icon><InfoFilled /></el-icon>
          — means not configured
        </p>
        <dl class="device-properties__list">
          <div
            v-for="property in properties"
            :key="property.property_id"
            class="device-properties__item"
          >
            <dt>
              <el-icon class="device-properties__icon">
                <component :is="icons[propertyIconName(property.name)]" />
              </el-icon>
              <span>{{ titleCase(property.name) }}</span>
            </dt>
            <dd :class="{ 'is-unavailable': !hasPropertyValue(property.value) }">
              {{ propertyDisplay(property.value) }}
              <small v-if="hasPropertyValue(property.value) && property.unit">{{
                normalizeUnit(property.unit)
              }}</small>
            </dd>
          </div>
        </dl>
      </template>
      <el-empty v-else-if="!loading && !error" description="No device information defined" />
    </LoadingBg>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import {
  Lightning,
  Odometer,
  Connection,
  Timer,
  Coin,
  Sunny,
  Clock,
  Grid,
  OfficeBuilding,
  Compass,
  Document,
  TrendCharts,
  InfoFilled,
} from '@element-plus/icons-vue'
import type { DeviceProperty } from '@/types/deviceCenter'
import {
  hasPropertyValue,
  propertyIconName,
  propertyDisplay,
} from '@/utils/deviceDetailPresentation'
import LoadingBg from '@/components/common/LoadingBg.vue'
import { normalizeUnit } from '@/utils/deviceCenter'

const props = defineProps<{
  properties: DeviceProperty[]
  loading: boolean
  error: boolean
}>()
/** Product libraries mix "Cell type" and "String Count"; keep acronyms like "AC" as written. */
const titleCase = (name: string) => name.replace(/\b([a-z])/g, (letter) => letter.toUpperCase())
const hasMissingValues = computed(() =>
  props.properties.some((property) => !hasPropertyValue(property.value)),
)
const icons = {
  Lightning,
  Odometer,
  Connection,
  Timer,
  Coin,
  Sunny,
  Clock,
  Grid,
  OfficeBuilding,
  Compass,
  Document,
  TrendCharts,
}
</script>

<style scoped lang="scss">
.device-properties {
  min-width: 0;
  &__note {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 0.08rem;
    margin: 0 0 0.1rem;
    color: var(--vt-text-secondary);
    font-size: clamp(12px, 0.12rem, 14px);
    line-height: 1.5;
    .el-icon {
      flex-shrink: 0;
    }
  }
  &__list {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    margin: 0;
    padding: 0;
    border: 1px solid var(--vt-border-color);
    border-radius: var(--vt-radius-sm);
    background: rgba(23, 35, 61, 0.28);
    overflow: hidden;
  }
  &__item {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 0.8fr);
    align-items: center;
    gap: 0.2rem;
    min-height: max(0.64rem, 52px);
    padding: 0.12rem 0.2rem;
    border-bottom: 1px solid var(--vt-border-color);
    min-width: 0;
    &:nth-child(odd) {
      border-right: 1px solid var(--vt-border-color);
    }
    &:last-child,
    &:nth-last-child(2):nth-child(odd) {
      border-bottom: 0;
    }
    dt {
      display: flex;
      align-items: center;
      gap: 0.12rem;
      min-width: 0;
      color: var(--vt-text-secondary);
      font-size: clamp(12px, 0.13rem, 15px);
      line-height: 1.5;
      overflow-wrap: anywhere;
    }
    dd {
      margin: 0;
      min-width: 0;
      color: var(--vt-text-primary);
      font-size: clamp(14px, 0.16rem, 18px);
      font-weight: 500;
      line-height: 1.5;
      text-align: right;
      overflow-wrap: anywhere;
      white-space: pre-wrap;
      font-variant-numeric: tabular-nums;
    }
    small {
      color: var(--vt-text-secondary);
      font-size: clamp(12px, 0.12rem, 14px);
      font-weight: 400;
      margin-left: 0.05rem;
    }
    .is-unavailable {
      color: var(--vt-text-secondary);
      font-weight: 400;
    }
  }
  &__icon {
    color: var(--vt-color-chart-pv);
    font-size: clamp(16px, 0.2rem, 22px);
    flex-shrink: 0;
  }
}
@media (max-width: 900px) {
  .device-properties {
    &__list {
      grid-template-columns: minmax(0, 1fr);
    }
    &__item {
      &:nth-child(odd) {
        border-right: 0;
      }
      &:nth-last-child(2):nth-child(odd) {
        border-bottom: 1px solid var(--vt-border-color);
      }
      &:last-child {
        border-bottom: 0;
      }
    }
  }
}
</style>
