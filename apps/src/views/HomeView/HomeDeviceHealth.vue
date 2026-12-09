<template>
  <ModuleCard title="Device Information" :loading="loading && !devices.length">
    <template #extra>
      <span
        v-if="error"
        class="home-device-health__tag is-error"
        title="Connection status could not be refreshed"
        >Unavailable</span
      >
      <span class="home-device-health__total">{{ health.summary.total }} devices</span>
    </template>

    <div v-if="!health.groups.length" class="home-device-health__empty">
      {{ loading ? '' : error ? 'Device status unavailable' : 'No devices in the saved topology' }}
    </div>
    <div v-else class="home-device-health">
      <ul class="home-device-health__groups">
        <li
          v-for="group in groups"
          :key="group.id"
          class="home-device-health__group"
          :class="{ 'has-fault': group.hasDisconnected }"
        >
          <DeviceGlyph :kind="group.glyphKind" :product-name="group.glyphProduct" />
          <span class="home-device-health__label">{{ group.label }}</span>
          <span class="home-device-health__dots">
            <RouterLink
              v-for="device in group.dots.shown"
              :key="device.instance_id"
              class="home-device-health__dot"
              :class="'is-' + device.connectionState.status"
              :to="{
                name: 'deviceDetail',
                params: { instanceId: device.instance_id },
                query: dataQuery,
              }"
              :title="`${device.instance_name} · ${device.connectionState.text}`"
              :aria-label="`${device.instance_name}, ${device.connectionState.text}`"
            />
            <RouterLink
              v-if="group.dots.hidden"
              class="home-device-health__more"
              :to="{
                name: 'devicesOverview',
                query: { ...dataQuery, type: group.kinds.join(',') },
              }"
              :title="`${group.dots.hidden} more ${group.label} devices`"
              >+{{ group.dots.hidden }}</RouterLink
            >
          </span>
          <span class="home-device-health__count">
            <strong>{{ group.connected }}</strong
            >/{{ group.devices.length }}
          </span>
        </li>
      </ul>
    </div>
  </ModuleCard>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { useRoute } from 'vue-router'
import ModuleCard from '@/components/card/ModuleCard.vue'
import DeviceGlyph from '@/views/Devices/components/DeviceGlyph.vue'
import { useHomepageDeviceConnections } from '@/composables/useHomepageDeviceConnections'
import { groupHomeDevices, visibleHomeDevices } from '@/utils/homeDeviceHealth'

const route = useRoute()
const dataQuery = computed(() => (route.query.data ? { data: route.query.data } : {}))
const { devices, loading, error } = useHomepageDeviceConnections()

const health = computed(() => groupHomeDevices(devices.value))

/** Dots plus the "+N" chip must fit one row of the ~1.8rem dot column. */
const MAX_DOTS = 9
const groups = computed(() =>
  health.value.groups.map((group) => ({
    ...group,
    dots: visibleHomeDevices(group.devices, MAX_DOTS),
  })),
)
</script>

<style scoped lang="scss">
.home-device-health {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding-top: 0.12rem;

  &__tag {
    white-space: nowrap;
    padding: 0.02rem 0.06rem;
    border: 1px solid var(--vt-border-color-soft);
    border-radius: var(--vt-radius-sm);
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-xs);
    line-height: 1.2;

    &.is-error {
      border-color: color-mix(in srgb, var(--vt-color-warning) 50%, transparent);
      color: var(--vt-color-warning);
    }
  }

  &__total {
    white-space: nowrap;
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-xs);
  }

  &__empty {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-base);
  }

  &__groups {
    flex: 1;
    min-height: 0;
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    /* 最多 5 个大类正好铺满；再多（Station/Environment/Other 等）改为滚动而不是压缩行高。 */
    overflow-y: auto;
    touch-action: pan-y;
    scrollbar-width: thin;
    scrollbar-color: rgba(255, 255, 255, 0.28) transparent;

    &::-webkit-scrollbar {
      width: 0.02rem;
    }

    &::-webkit-scrollbar-track {
      background: transparent;
    }

    &::-webkit-scrollbar-thumb {
      background: rgba(255, 255, 255, 0.28);
      border-radius: 999px;
    }
  }

  &__group {
    flex: 1 1 0;
    /* 行高下限：超过容器时由 __groups 滚动，避免 flex 压缩到图标挤压变形。 */
    min-height: 0.34rem;
    overflow: hidden;
    display: flex;
    align-items: center;
    gap: 0.1rem;
    padding: 0 0.06rem;
    border-bottom: 1px solid var(--vt-border-color-soft);
    border-left: 2px solid transparent;

    &:last-child {
      border-bottom: none;
    }

    &.has-fault {
      border-left-color: var(--vt-color-danger);
      background: color-mix(in srgb, var(--vt-color-danger) 8%, transparent);
    }

    :deep(.device-glyph) {
      width: 0.26rem;
      height: 0.26rem;
      padding: 0.03rem;

      .el-icon {
        font-size: 0.16rem;
      }
    }
  }

  &__label {
    width: 0.72rem;
    flex: none;
    color: var(--vt-text-primary);
    font-size: var(--vt-font-size-base);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  &__dots {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 0.06rem;
    overflow: hidden;
  }

  &__more {
    flex: none;
    padding: 0 0.04rem;
    border: 1px solid var(--vt-border-color-soft);
    border-radius: var(--vt-radius-sm);
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-xs);
    font-variant-numeric: tabular-nums;
    line-height: 1.4;
    text-decoration: none;
    transition:
      color 150ms,
      border-color 150ms;

    &:hover,
    &:focus-visible {
      color: var(--vt-text-primary);
      border-color: var(--vt-text-secondary);
    }
  }

  &__dot {
    position: relative;
    display: block;
    width: 0.1rem;
    height: 0.1rem;
    border-radius: 50%;
    flex: none;
    background: transparent;

    &::before {
      content: '';
      position: absolute;
      inset: -0.05rem;
    }

    &.is-connected {
      background: var(--vt-color-success);
    }
    &.is-disconnected {
      background: var(--vt-color-danger);
    }
    &.is-partial {
      background: var(--vt-color-warning);
    }

    &:hover,
    &:focus-visible {
      outline: 1px solid var(--vt-text-primary);
      outline-offset: 0.02rem;
    }
  }

  &__count {
    flex: none;
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-xs);
    font-variant-numeric: tabular-nums;

    strong {
      color: var(--vt-text-primary);
      font-size: var(--vt-font-size-base);
    }
  }
}
</style>
