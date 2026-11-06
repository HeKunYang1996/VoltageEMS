import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import { getOverviewInstances, getOverviewProduct, getOverviewTopology } from '@/api/deviceCenter'
import type {
  DeviceInstance,
  DeviceProduct,
  DeviceSnapshot,
  DeviceTopologyFlow,
} from '@/types/deviceCenter'
import { buildDeviceOverview, normalizeProductName } from '@/utils/deviceCenter'
import wsManager from '@/utils/websocket'
import useTopologySubscribe from '@/composables/useTopologySubscribe'

export function useDeviceCenter() {
  const instances = shallowRef<DeviceInstance[]>([])
  const topology = shallowRef<DeviceTopologyFlow>({ nodes: [], edges: [] })
  const products = shallowRef<Record<string, DeviceProduct>>({})
  const snapshots = ref<Record<number, DeviceSnapshot>>({})
  const loading = ref(false)
  const error = ref('')
  const warning = ref('')
  const now = ref(Date.now())
  const connected = computed(() => wsManager.isConnected.value)
  let disposed = false
  let timer: ReturnType<typeof setInterval> | undefined

  const overview = computed(() =>
    buildDeviceOverview(
      instances.value,
      topology.value,
      products.value,
      snapshots.value,
      now.value,
      connected.value,
    ),
  )

  async function refresh() {
    if (loading.value || disposed) return
    loading.value = true
    error.value = ''
    try {
      const nextTopology = await getOverviewTopology()
      if (disposed) return
      const ids = [
        ...new Set(
          nextTopology.nodes.flatMap((node) => {
            const id = node.data.instanceId
            return typeof id === 'number' && Number.isInteger(id) && id > 0 ? [id] : []
          }),
        ),
      ]
      const nextInstances = await getOverviewInstances(ids)
      if (disposed) return
      topology.value = nextTopology
      instances.value = nextInstances
      const notices: string[] = []
      if (nextInstances.length < ids.length)
        notices.push('Some devices bound in the saved topology could not be loaded.')

      const productNames = [...new Set(instances.value.map((i) => i.product_name))]
      const nextProducts: Record<string, DeviceProduct> = {}
      // Limit concurrent reads for sites with many different product definitions.
      for (let offset = 0; offset < productNames.length; offset += 6) {
        const names = productNames.slice(offset, offset + 6)
        const results = await Promise.allSettled(names.map(getOverviewProduct))
        results.forEach((result, index) => {
          if (result.status === 'fulfilled') nextProducts[names[index]] = result.value
          else notices.push(`Point definitions unavailable: ${names[index]}.`)
        })
        if (disposed) return
      }
      products.value = nextProducts
      warning.value = notices.join(' ')
      const retained = new Set(instances.value.map((i) => i.instance_id))
      snapshots.value = Object.fromEntries(
        Object.entries(snapshots.value).filter(([id]) => retained.has(Number(id))),
      )
    } catch {
      if (!disposed)
        error.value =
          'Unable to load the saved station topology and its devices. Check the connection and try again.'
    } finally {
      if (!disposed) loading.value = false
    }
  }

  const subscriptionIds = computed(() =>
    instances.value
      .filter(
        (i) =>
          !['station', 'environment', 'ess', 'generator'].includes(
            normalizeProductName(i.product_name),
          ),
      )
      .map((i) => i.instance_id),
  )
  useTopologySubscribe(
    () => subscriptionIds.value,
    { source: 'inst', dataTypes: ['M'], interval: 1000 },
    {
      onBatchDataUpdate(data) {
        if (disposed || !connected.value || !('updates' in data)) return
        const retained = new Set(subscriptionIds.value)
        for (const update of data.updates) {
          const batch = update as typeof update & { source?: string; ts?: Record<string, unknown> }
          if (
            batch.source !== 'inst' ||
            String(batch.data_type) !== 'M' ||
            !retained.has(batch.channel_id)
          )
            continue
          snapshots.value[batch.channel_id] = {
            values: batch.values ?? {},
            timestamps: batch.ts ?? {},
          }
        }
        now.value = Date.now()
      },
    },
  )

  onMounted(() => {
    void refresh()
    timer = setInterval(() => {
      now.value = Date.now()
    }, 5000)
  })
  onUnmounted(() => {
    disposed = true
    if (timer) clearInterval(timer)
  })

  return { overview, loading, error, warning, connected, now, refresh }
}
