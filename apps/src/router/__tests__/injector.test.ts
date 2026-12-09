import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createMemoryHistory, createRouter } from 'vue-router'

const user = vi.hoisted(() => ({
  roles: ['Viewer'],
  routesInjected: false,
  clearUserData: vi.fn(),
}))
vi.mock('@/stores/user', () => ({ useUserStore: () => user }))
vi.mock('@/router', () => ({
  router: createRouter({
    history: createMemoryHistory(),
    routes: [{ path: '/', name: 'main', component: { render: () => null }, children: [] }],
  }),
}))
vi.mock('@/router/dynamic-routes', () => ({
  dynamicRoutes: [
    {
      path: '/alarm',
      name: 'alarm',
      meta: { roles: ['Admin', 'Viewer'] },
      children: [
        {
          path: 'history',
          name: 'history',
          component: { render: () => null },
          meta: { roles: ['Admin', 'Viewer'] },
        },
        {
          path: 'rules',
          name: 'rules',
          component: { render: () => null },
          meta: { roles: ['Admin'] },
        },
      ],
    },
  ],
}))
import { router } from '@/router'
import { ensureRoutesInjected, resetDynamicRoutes } from '../injector'

beforeEach(() => {
  resetDynamicRoutes()
  user.roles = ['Viewer']
  user.clearUserData.mockClear()
})
describe('dynamic route groups', () => {
  it('retains allowed children on componentless groups and navigates without warnings', async () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      await ensureRoutesInjected()
      const group = router.getRoutes().find((route) => route.name === 'alarm')!
      expect(group.children.map((child) => child.name)).toEqual(['history'])
      expect(router.hasRoute('rules')).toBe(false)
      await router.push('/alarm/history')
      expect(router.currentRoute.value.name).toBe('history')
      expect(warn).not.toHaveBeenCalled()
    } finally {
      warn.mockRestore()
    }
  })
  it('preserves all admin children, injects once, and removes the group on reset', async () => {
    user.roles = ['Admin']
    await ensureRoutesInjected()
    expect(router.hasRoute('rules')).toBe(true)
    const count = router.getRoutes().length
    await ensureRoutesInjected()
    expect(router.getRoutes()).toHaveLength(count)
    resetDynamicRoutes()
    expect(router.hasRoute('alarm')).toBe(false)
    expect(router.hasRoute('history')).toBe(false)
    expect(router.hasRoute('rules')).toBe(false)
    expect(user.routesInjected).toBe(false)
  })
})
