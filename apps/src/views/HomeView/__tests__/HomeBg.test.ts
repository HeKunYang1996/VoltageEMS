import { mount } from '@vue/test-utils'
import { describe, expect, it } from 'vitest'
import HomeBg from '../HomeBg.vue'

/** 新版拓扑只驱动 PV / Load 两条轨道，柴油机为静态轨道。 */
const data = (pv: unknown, load = pv, diesel = pv) => ({
  pv: { P: { rawValue: pv } },
  load: { P: { rawValue: load } },
  diesel: { p: { rawValue: diesel } },
  ess: {},
})

describe('homepage energy flow', () => {
  it.each([null, undefined, '', ' ', '-', 'NaN', NaN, Infinity, false, {}, 0, '0'])(
    'keeps lines static for missing, invalid or zero power: %s',
    (power) => {
      const wrapper = mount(HomeBg, { props: { data: data(power) } })
      // 无有效功率时不渲染流动箭头
      expect(wrapper.findAll('.flow-arrows')).toHaveLength(0)
      // 两条轨道始终存在，只是处于 inactive
      expect(wrapper.findAll('[data-flow]')).toHaveLength(2)
      expect(wrapper.findAll('.flow-track--inactive').length).toBeGreaterThan(0)
      wrapper.unmount()
    },
  )

  it('marks PV and Load forward on positive readings', () => {
    const wrapper = mount(HomeBg, { props: { data: data(20, 30, 10) } })
    expect(wrapper.find('[data-flow="pv"]').attributes('data-direction')).toBe('forward')
    expect(wrapper.find('[data-flow="load"]').attributes('data-direction')).toBe('forward')
    expect(wrapper.findAll('.flow-arrows')).toHaveLength(2)
    wrapper.unmount()
  })

  it('reverses on negative readings', async () => {
    const wrapper = mount(HomeBg, { props: { data: data(20) } })
    await wrapper.setProps({ data: data(-20) })
    expect(wrapper.find('[data-flow="pv"]').attributes('data-direction')).toBe('reverse')
    expect(wrapper.find('[data-flow="load"]').attributes('data-direction')).toBe('reverse')
    wrapper.unmount()
  })

  it('stops each branch independently when its data disappears', async () => {
    const wrapper = mount(HomeBg, { props: { data: data(12, 12) } })
    expect(wrapper.findAll('.flow-arrows')).toHaveLength(2)

    await wrapper.setProps({ data: data(null, 12) })
    // PV 停止，Load 继续
    expect(wrapper.find('[data-flow="pv"]').attributes('data-direction')).toBe('unknown')
    expect(wrapper.find('[data-flow="load"]').attributes('data-direction')).toBe('forward')

    await wrapper.setProps({ data: data(null, null) })
    expect(wrapper.findAll('.flow-arrows')).toHaveLength(0)
    wrapper.unmount()
  })

  it('renders four topology cards with live point values', () => {
    const wrapper = mount(HomeBg, {
      props: {
        data: {
          pv: { P: { name: 'Total Power', value: '32', unit: 'kW' } },
          load: { P: { name: 'Load Power', value: '46', unit: 'kW' } },
          diesel: { p: { name: 'Diesel Power', value: '15', unit: 'kW' } },
          ess: {
            p: { name: 'ESS Power', value: '32', unit: 'kW' },
            soc: { name: 'SOC', value: '44', unit: '%' },
          },
        },
      },
    })
    const cards = wrapper.findAll('[data-card]')
    expect(cards.map((card) => card.attributes('data-card'))).toEqual([
      'pv',
      'load',
      'ess',
      'diesel',
    ])
    expect(wrapper.text()).toContain('32')
    expect(wrapper.text()).toContain('44')
    wrapper.unmount()
  })
})
