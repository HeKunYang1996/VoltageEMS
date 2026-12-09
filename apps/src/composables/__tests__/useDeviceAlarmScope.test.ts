import { defineComponent, h, reactive, nextTick } from 'vue'
import { mount } from '@vue/test-utils'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useDeviceAlarmScope } from '../useDeviceAlarmScope'

const route = reactive<{ query: Record<string, unknown> }>({ query: {} })
const router = { replace: vi.fn(), push: vi.fn() }
vi.mock('vue-router', () => ({ useRoute: () => route, useRouter: () => router }))
const wrappers: ReturnType<typeof mount>[] = []
afterEach(() => {
  wrappers.splice(0).forEach((w) => w.unmount())
  vi.clearAllMocks()
})
function setup(query: Record<string, unknown>) {
  route.query = query
  const refresh = vi.fn()
  let scope!: ReturnType<typeof useDeviceAlarmScope>
  wrappers.push(
    mount(
      defineComponent({
        setup() {
          scope = useDeviceAlarmScope(refresh)
          return () => h('div')
        },
      }),
    ),
  )
  return { scope, refresh }
}
describe('device scope in the alarm center', () => {
  it('scopes by exact instance identity, refreshes on a scope change, and can return to the device', async () => {
    const { scope, refresh } = setup({ instanceId: '2', deviceName: 'Roof inverter' })
    expect(scope.fixedParams()).toEqual({ service_type: 'inst', channel_id: 2 })
    expect(scope.deviceLabel.value).toBe('Roof inverter (#2)')
    scope.openDevice()
    expect(router.push).toHaveBeenCalledWith({ name: 'deviceDetail', params: { instanceId: 2 } })
    route.query = { instanceId: '3', deviceName: 'Roof inverter' }
    await nextTick()
    expect(refresh).toHaveBeenCalledOnce()
    expect(scope.fixedParams()).toEqual({ service_type: 'inst', channel_id: 3 })
    scope.clearScope()
    expect(router.replace).toHaveBeenCalledWith({ query: {} })
  })
  it.each(['0', '-1', 'NaN', '1.5', '9007199254740992', ['2', '3'], undefined])(
    'does not treat invalid instance ID %s as a device scope',
    (instanceId) => {
      const { scope } = setup({ instanceId })
      expect(scope.instanceId.value).toBeNull()
      expect(scope.fixedParams()).toEqual({})
    },
  )
})
