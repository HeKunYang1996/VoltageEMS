import { defineComponent, h, ref } from 'vue'
import { mount } from '@vue/test-utils'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { DeviceConnectionStatus, DeviceKind } from '@/types/deviceCenter'
import HomeDeviceHealth from '../HomeDeviceHealth.vue'

const state = vi.hoisted(() => ({ query: {} as Record<string, string>, demo: false }))
const composable = vi.hoisted(() => ({ value: null as any }))

vi.mock('vue-router', () => ({
  useRoute: () => ({ query: state.query }),
}))
vi.mock('@/composables/useHomepageDemo', () => ({ isHomepageDemoMode: () => state.demo }))
vi.mock('@/composables/useHomepageDeviceConnections', () => ({
  useHomepageDeviceConnections: () => composable.value,
}))
vi.mock('@/views/Devices/components/DeviceGlyph.vue', () => ({ default: { template: '<span />' } }))

const ModuleCard = defineComponent({
  setup:
    (_, { slots }) =>
    () =>
      h('div', [slots.extra?.(), slots.default?.()]),
})
const RouterLink = defineComponent({
  props: ['to'],
  setup:
    (props, { slots, attrs }) =>
    () =>
      h('a', { ...attrs, 'data-to': JSON.stringify(props.to) }, slots.default?.()),
})
const options = { global: { stubs: { ModuleCard, RouterLink } } }

const device = (
  id: number,
  product: string,
  status: DeviceConnectionStatus,
  productType: string,
  kind: DeviceKind,
) => ({
  instance_id: id,
  instance_name: `device_${id}`,
  product_name: product,
  productType,
  kind,
  connectionState: { status, text: status[0]!.toUpperCase() + status.slice(1) },
})

describe('HomeDeviceHealth', () => {
  beforeEach(() => {
    state.query = { data: 'live' }
    state.demo = false
    composable.value = {
      devices: ref([
        device(1, 'PV_Group', 'connected', 'PV', 'pv'),
        device(2, 'AC_Inverter', 'connected', 'AC_Inverter', 'inverter'),
        device(3, 'PCS', 'disconnected', 'PCS', 'pcs'),
        device(4, 'Battery', 'partial', 'Battery', 'battery'),
        device(5, 'Meter', 'connected', 'Meter', 'meter'),
      ]),
      loading: ref(false),
      error: ref(false),
    }
  })

  it('rolls fine-grained product types into the same major categories as the topology library', () => {
    const wrapper = mount(HomeDeviceHealth, options)
    expect(wrapper.findAll('.home-device-health__label').map((l) => l.text())).toEqual([
      'Inverter',
      'ESS',
      'Generator',
      'Meter',
    ])
    expect(wrapper.findAll('.home-device-health__group.has-fault')).toHaveLength(1)
    expect(wrapper.find('.home-device-health__group.has-fault').text()).toContain('ESS')
    expect(wrapper.findAll('.home-device-health__dot')).toHaveLength(5)
    expect(wrapper.find('.home-device-health__count').text()).toBe('1/1')
    expect(wrapper.text()).toContain('5 devices')
    expect(wrapper.find('.home-device-health__tag').exists()).toBe(false)
    expect(wrapper.find('.home-device-health__more').exists()).toBe(false)
  })

  it('links a folded group to the device page with every kind in it', () => {
    composable.value.devices = ref([
      device(1, 'PCS', 'connected', 'ESS', 'pcs'),
      ...Array.from({ length: 11 }, (_, i) =>
        device(i + 2, 'Battery', 'connected', 'ESS', 'battery'),
      ),
    ])
    const wrapper = mount(HomeDeviceHealth, options)
    expect(wrapper.findAll('.home-device-health__dot')).toHaveLength(8)
    expect(wrapper.find('.home-device-health__more').text()).toBe('+4')
    expect(JSON.parse(wrapper.find('.home-device-health__more').attributes('data-to')!)).toEqual({
      name: 'devicesOverview',
      query: { data: 'live', type: 'pcs,battery' },
    })
  })

  it('uses topology statuses even when demo mode is enabled elsewhere', () => {
    state.demo = true
    composable.value.error = ref(true)
    const wrapper = mount(HomeDeviceHealth, options)
    expect(wrapper.find('.home-device-health__tag').exists()).toBe(true)
    expect(wrapper.findAll('.home-device-health__dot')).toHaveLength(5)
  })

  it('shows an unavailable message when the topology cannot load', () => {
    composable.value = { devices: ref([]), loading: ref(false), error: ref(true) }
    const wrapper = mount(HomeDeviceHealth, options)
    expect(wrapper.find('.home-device-health__empty').text()).toBe('Device status unavailable')
  })
})
