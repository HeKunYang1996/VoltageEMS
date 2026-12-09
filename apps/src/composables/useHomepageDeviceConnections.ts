import { computed } from 'vue'
import { useDeviceCenter } from '@/composables/useDeviceCenter'

/** Homepage and Device share exactly the same M/A collection policy and live source. */
export function useHomepageDeviceConnections() {
  const center = useDeviceCenter({ pollInventory: true })
  return {
    devices: computed(() => center.overview.value.devices),
    loading: center.loading,
    error: computed(() => !!center.error.value),
    refresh: center.refresh,
  }
}
