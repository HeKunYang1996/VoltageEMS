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
      props: { instanceId: 6, instanceName: 'Inverter' },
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

  it('filters current records by level only after Search', async () => {
    vi.mocked(getDeviceAlarms).mockResolvedValue({ list: [], total: 0 })
    const wrapper = mount(DeviceAlarms, {
      props: { instanceId: 6, instanceName: 'Inverter' },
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
})
