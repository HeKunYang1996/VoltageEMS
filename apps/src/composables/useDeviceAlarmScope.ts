import { computed, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'

/** Device names are display text; source and numeric instance ID define the scope. */
export function useDeviceAlarmScope(refresh: () => void) {
  const route = useRoute()
  const router = useRouter()
  const instanceId = computed(() => {
    const raw = route.query.instanceId
    if (typeof raw !== 'string' || !/^[1-9]\d*$/.test(raw)) return null
    const id = Number(raw)
    return Number.isSafeInteger(id) ? id : null
  })
  const deviceLabel = computed(() => {
    const name = route.query.deviceName
    return typeof name === 'string' && name
      ? `${name} (#${instanceId.value})`
      : `Device #${instanceId.value}`
  })
  const fixedParams = () =>
    instanceId.value === null ? {} : { service_type: 'inst', channel_id: instanceId.value }
  watch(instanceId, refresh)
  function clearScope() {
    const { instanceId: _id, deviceName: _name, ...query } = route.query
    void router.replace({ query })
  }
  function openDevice() {
    if (instanceId.value !== null)
      void router.push({ name: 'deviceDetail', params: { instanceId: instanceId.value } })
  }
  return { instanceId, deviceLabel, fixedParams, clearScope, openDevice }
}
