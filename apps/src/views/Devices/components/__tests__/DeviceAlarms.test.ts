import { flushPromises, mount } from '@vue/test-utils'
import { afterEach, describe, expect, it, vi } from 'vitest'
import DeviceAlarms from '../DeviceAlarms.vue'
import { getDeviceAlarms } from '@/api/deviceCenter'
vi.mock('element-plus/es/components/base/style/css', () => ({}))
vi.mock('element-plus/es/components/loading/style/css', () => ({}))
vi.mock('element-plus/es/components/pagination/style/css', () => ({}))
vi.mock('element-plus/es/components/table/style/css', () => ({}))
vi.mock('element-plus/es/components/table-column/style/css', () => ({}))
vi.mock('element-plus/es/components/alert/style/css', () => ({}))
vi.mock('element-plus/es/components/button/style/css', () => ({}))
vi.mock('element-plus/es/components/icon/style/css', () => ({}))
vi.mock('element-plus/es/components/form/style/css', () => ({}))
vi.mock('element-plus/es/components/form-item/style/css', () => ({}))
vi.mock('element-plus/es/components/select/style/css', () => ({}))
vi.mock('element-plus/es/components/option/style/css', () => ({}))
vi.mock('element-plus/es/components/date-picker/style/css', () => ({}))
vi.mock('element-plus/es/components/message/style/css', () => ({}))
vi.mock('element-plus/es/components/message-box/style/css', () => ({}))
vi.mock('@/api/deviceCenter', () => ({ getDeviceAlarms: vi.fn() }))
const wrappers: ReturnType<typeof mount>[] = []
afterEach(() => {
  wrappers.splice(0).forEach((wrapper) => wrapper.unmount())
  vi.clearAllMocks()
})
describe('device alarm pagination', () => {
  it('keeps the selected page while the next response is pending', async () => {
    vi.mocked(getDeviceAlarms).mockResolvedValueOnce({ list: [], total: 41 })
    let finishNext!: (value: { list: []; total: number }) => void
    vi.mocked(getDeviceAlarms).mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finishNext = resolve
        }),
    )
    const wrapper = mount(DeviceAlarms, {
      props: { instanceId: 6, instanceName: 'Inverter', mock: false },
      global: {
        stubs: {
          ElTable: { template: '<div><slot /></div>' },
          ElTableColumn: true,
          RouterLink: true,
        },
      },
    })
    wrappers.push(wrapper)
    await flushPromises()
    const next = wrapper.findAll('.el-pager li').find((item) => item.text() === '2')!
    await next.trigger('click')
    await flushPromises()
    expect(getDeviceAlarms).toHaveBeenLastCalledWith(6, 2, undefined)
    expect(getDeviceAlarms).toHaveBeenCalledTimes(2)
    expect(wrapper.find('.el-pager .is-active').text()).toBe('2')
    finishNext({ list: [], total: 41 })
    await flushPromises()
    expect(wrapper.find('.el-pager .is-active').text()).toBe('2')
    expect(getDeviceAlarms).toHaveBeenCalledTimes(2)
  })

  it('builds mock alarms from the device readings without calling the API', async () => {
    const metric = (id: number, name: string, value: string, unit: string) => ({
      id,
      name,
      value,
      unit,
      timestamp: 1,
      available: true,
      quality: 'fresh' as const,
    })
    const wrapper = mount(DeviceAlarms, {
      props: {
        instanceId: 13,
        instanceName: 'pcs_01',
        mock: true,
        samplePoints: [
          { ...metric(14, 'Start Stop Status', 'Running', ''), tone: 'success' as const },
          metric(1, 'Total Power', '1,200', 'kW'),
          metric(2, 'DC Power', '37.5', 'kW'),
        ],
      },
      global: {
        stubs: {
          ElTable: {
            props: ['data'],
            template:
              '<ul class="rows"><li v-for="r in data">{{ r.rule_name }}|{{ r.current_value }}</li></ul>',
          },
          ElTableColumn: true,
          RouterLink: true,
        },
      },
    })
    wrappers.push(wrapper)
    await flushPromises()
    expect(getDeviceAlarms).not.toHaveBeenCalled()
    expect(wrapper.findAll('.rows li').map((item) => item.text())).toEqual([
      'Total Power high|1200',
      'DC Power low|37.5',
    ])
  })

  it('filters current records by level only after Search', async () => {
    vi.mocked(getDeviceAlarms).mockResolvedValue({ list: [], total: 0 })
    const wrapper = mount(DeviceAlarms, {
      props: { instanceId: 6, instanceName: 'Inverter', mock: false },
      global: { stubs: { ElTable: { template: '<div><slot /></div>' }, ElTableColumn: true } },
    })
    wrappers.push(wrapper)
    await flushPromises()
    wrapper.findComponent({ name: 'ElSelect' }).vm.$emit('update:modelValue', 2)
    await flushPromises()
    expect(getDeviceAlarms).toHaveBeenCalledTimes(1)
    await wrapper
      .findAll('button')
      .find((button) => button.text() === 'Search')!
      .trigger('click')
    await flushPromises()
    expect(getDeviceAlarms).toHaveBeenLastCalledWith(6, 1, 2)
    await wrapper
      .findAll('button')
      .find((button) => button.text() === 'Reload')!
      .trigger('click')
    await flushPromises()
    expect(getDeviceAlarms).toHaveBeenLastCalledWith(6, 1, undefined)
  })

  it('switches to this device alarm history', async () => {
    const metric = (id: number, name: string, value: string) => ({
      id,
      name,
      value,
      unit: 'kW',
      timestamp: 1,
      available: true,
      quality: 'fresh' as const,
    })
    const wrapper = mount(DeviceAlarms, {
      props: {
        instanceId: 13,
        instanceName: 'pcs_01',
        mock: true,
        samplePoints: [metric(1, 'Total Power', '45'), metric(2, 'DC Power', '37.5')],
      },
      global: {
        stubs: {
          ElTable: {
            props: ['data'],
            template:
              '<ul class="rows"><li v-for="r in data">{{ r.channel_id }}|{{ r.point_name }}</li></ul>',
          },
          ElTableColumn: true,
          IconButton: true,
        },
      },
    })
    wrappers.push(wrapper)
    await flushPromises()
    await wrapper.findAll('[role="tab"]')[1]!.trigger('click')
    await flushPromises()
    const rows = wrapper.findAll('.rows li').map((item) => item.text())
    expect(rows).toHaveLength(12)
    expect(rows.every((row) => row.startsWith('13|'))).toBe(true)
    expect(getDeviceAlarms).not.toHaveBeenCalled()
  })
})
