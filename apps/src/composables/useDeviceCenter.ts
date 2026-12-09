import { getInstancePoints } from '@/api/devicesManagement'
import type { InstancePointList } from '@/types/deviceConfiguration'
import { computed, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue'
import { getOverviewInstances, getOverviewProduct, getOverviewTopology } from '@/api/deviceCenter'
import type {
  DeviceInstance,
  DeviceProduct,
  DeviceSnapshot,
  DeviceTopologyFlow,
} from '@/types/deviceCenter'
import { useRoute } from 'vue-router'
import {
  buildDeviceOverview,
  devicePointAvailability,
  normalizeProductName,
} from '@/utils/deviceCenter'
import { buildDeviceSample } from '@/utils/deviceCenterSample'
import wsManager from '@/utils/websocket'
import useTopologySubscribe from '@/composables/useTopologySubscribe'
import { isHomepageDemoMode } from '@/composables/useHomepageDemo'
import { isSampleDataEnabled } from '@/utils/sampleData'

const NON_DEVICE_PRODUCTS = ['station', 'environment', 'env', 'ess', 'generator']

export function useDeviceCenter(options: { pollInventory?: boolean } = {}) {
  const instances = shallowRef<DeviceInstance[]>([])
  const topology = shallowRef<DeviceTopologyFlow>({ nodes: [], edges: [] })
  const products = shallowRef<Record<string, DeviceProduct>>({})
  const snapshots = ref<Record<number, DeviceSnapshot>>({})
  const actionSnapshots = ref<Record<number, DeviceSnapshot>>({})
  const points = shallowRef<Record<number, InstancePointList>>({})
  let pointsPending = false
  let ticks = 0
  const loading = ref(false)
  const error = ref('')
  const warning = ref('')
  const now = ref(Date.now())
  const connected = computed(() => wsManager.isConnected.value)
  let disposed = false
  let timer: ReturnType<typeof setInterval> | undefined

  const route = useRoute()
  /** Demo builds, and development unless `?data=live`, use generated readings and states. */
  const sampleMode = computed(
    () => isHomepageDemoMode() || (isSampleDataEnabled() && route?.query.data !== 'live'),
  )
  // Same topology order and filtering as the homepage, so sample states match across pages.
  const sampleDevices = computed(() => {
    const byId = new Map(instances.value.map((item) => [item.instance_id, item]))
    const ids = [
      ...new Set(topology.value.nodes.map((node) => node.data.instanceId).filter(Boolean)),
    ]
    return ids.flatMap((id) => {
      const item = byId.get(id as number)
      return item && !NON_DEVICE_PRODUCTS.includes(normalizeProductName(item.product_name))
        ? [item]
        : []
    })
  })

  const sample = computed(() =>
    sampleMode.value ? buildDeviceSample(sampleDevices.value, products.value, now.value) : null,
  )
  /** Snapshots shown to views: generated in sample mode, live WebSocket data otherwise. */
  const displaySnapshots = computed(() => sample.value?.snapshots ?? snapshots.value)

  const overview = computed(() =>
    buildDeviceOverview(
      instances.value,
      topology.value,
      products.value,
      displaySnapshots.value,
      now.value,
      sample.value ? true : connected.value,
      sample.value?.pointStates ??
        Object.fromEntries(
          instances.value.map((device) => [
            device.instance_id,
            devicePointAvailability(
              points.value[device.instance_id],
              snapshots.value[device.instance_id],
              actionSnapshots.value[device.instance_id],
              now.value,
              connected.value,
            ),
          ]),
        ),
    ),
  )

  async function refreshPoints() {
    if (pointsPending || disposed) return
    pointsPending = true
    const ids = instances.value
      .filter((device) => !NON_DEVICE_PRODUCTS.includes(normalizeProductName(device.product_name)))
      .map((device) => device.instance_id)
    const next: Record<number, InstancePointList> = {}
    try {
      for (let offset = 0; offset < ids.length; offset += 6) {
        await Promise.all(
          ids.slice(offset, offset + 6).map(async (id) => {
            try {
              const response = await getInstancePoints(id)
              if (
                response.success &&
                Array.isArray(response.data?.measurements) &&
                Array.isArray(response.data?.actions)
              )
                next[id] = response.data
            } catch {
              /* A failed definition read cannot prove data completeness. */
            }
          }),
        )
        if (disposed) return
      }
      if (!disposed) points.value = next
    } finally {
      pointsPending = false
    }
  }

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
      const inventory = new Map(nextInstances.map((device) => [device.instance_id, device]))
      instances.value = ids.map(
        (id) =>
          inventory.get(id) ?? {
            instance_id: id,
            instance_name:
              nextTopology.nodes.find((node) => node.data.instanceId === id)?.data.label ||
              `Device #${id}`,
            product_name:
              nextTopology.nodes.find((node) => node.data.instanceId === id)?.data.productName ||
              '',
          },
      )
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
      await refreshPoints()
      const retained = new Set(instances.value.map((i) => i.instance_id))
      for (const state of [snapshots, actionSnapshots]) {
        state.value = Object.fromEntries(
          Object.entries(state.value).filter(([id]) => retained.has(Number(id))),
        )
      }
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
      .filter((i) => !NON_DEVICE_PRODUCTS.includes(normalizeProductName(i.product_name)))
      .map((i) => i.instance_id),
  )
  function applyUpdate(batch: {
    source?: string
    data_type: string
    channel_id: number
    values: Record<string, unknown>
    ts?: Record<string, unknown>
  }) {
    if (
      disposed ||
      !connected.value ||
      batch.source !== 'inst' ||
      !['M', 'A'].includes(batch.data_type) ||
      !subscriptionIds.value.includes(batch.channel_id)
    )
      return
    const target = batch.data_type === 'M' ? snapshots : actionSnapshots
    const previous = target.value[batch.channel_id]
    const timestamps = Object.fromEntries(
      Object.keys(batch.values ?? {}).map((key) => [key, batch.ts?.[key] ?? null]),
    )
    target.value[batch.channel_id] = {
      values: { ...previous?.values, ...batch.values },
      timestamps: { ...previous?.timestamps, ...timestamps },
    }
    now.value = Date.now()
  }
  useTopologySubscribe(
    () => subscriptionIds.value,
    { source: 'inst', dataTypes: ['M', 'A'], interval: 1000 },
    {
      onDataUpdate: applyUpdate,
      onBatchDataUpdate(data) {
        if ('updates' in data) data.updates.forEach(applyUpdate)
      },
    },
  )
  // Cached values must not make a reconnected socket look fully collected.
  watch(connected, (value) => {
    if (!value) {
      snapshots.value = {}
      actionSnapshots.value = {}
    }
  })

  onMounted(() => {
    void refresh()
    timer = setInterval(() => {
      now.value = Date.now()
      if (++ticks % 2 === 0 && !sampleMode.value) {
        if (options.pollInventory) void refresh()
        else if (!loading.value) void refreshPoints()
      }
    }, 5000)
  })
  onUnmounted(() => {
    disposed = true
    if (timer) clearInterval(timer)
  })

  return {
    overview,
    products,
    snapshots: displaySnapshots,
    loading,
    error,
    warning,
    connected,
    now,
    refresh,
    sampleMode,
  }
}
