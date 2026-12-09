import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const mocks = vi.hoisted(() => ({
  global: { loading: false },
  user: { token: 'access-token', clearUserData: vi.fn() },
}))

vi.mock('@/stores/global', () => ({ useGlobalStore: () => mocks.global }))
vi.mock('@/stores/user', () => ({ useUserStore: () => mocks.user }))
vi.mock('element-plus', () => ({
  ElMessage: { success: vi.fn(), error: vi.fn(), warning: vi.fn() },
}))

/** 记录每个 CancelToken.source() 实例，用于断言取消行为 */
const createdSources: Array<{ token: unknown; cancel: ReturnType<typeof vi.fn> }> = []

vi.mock('axios', async (importOriginal) => {
  const actual = await importOriginal<typeof import('axios')>()
  const instance = {
    defaults: {},
    get: vi.fn(),
    post: vi.fn(),
    put: vi.fn(),
    delete: vi.fn(),
    patch: vi.fn(),
    // request.ts 通过 use() 注册拦截器，这里保存回调供测试直接驱动
    interceptors: {
      request: {
        onFulfilled: undefined as ((c: any) => any) | undefined,
        onRejected: undefined as ((e: any) => any) | undefined,
        use(f: (c: any) => any, r?: (e: any) => any) {
          this.onFulfilled = f
          this.onRejected = r
        },
      },
      response: {
        onFulfilled: undefined as ((r: any) => any) | undefined,
        onRejected: undefined as ((e: any) => any) | undefined,
        use(f: (r: any) => any, r?: (e: any) => any) {
          this.onFulfilled = f
          this.onRejected = r
        },
      },
    },
  }

  return {
    ...actual,
    default: {
      ...actual.default,
      create: () => instance,
      CancelToken: {
        source: () => {
          const source = { token: `token-${createdSources.length}`, cancel: vi.fn() }
          createdSources.push(source)
          return source
        },
      },
      isCancel: (e: any) => e?.__cancel === true,
    },
  }
})

type RequestModule = typeof import('../request')

const load = async (): Promise<{ mod: RequestModule; service: any }> => {
  vi.resetModules()
  createdSources.length = 0
  mocks.global.loading = false
  const mod = await import('../request')
  return { mod, service: (mod as any).service }
}

const requestConfig = (overrides: Record<string, unknown> = {}) => ({
  url: '/api/v1/auth/users/_page',
  method: 'post',
  data: { current: 1 },
  headers: {},
  ...overrides,
})

const successResponse = (config: any) => ({
  status: 200,
  statusText: 'OK',
  headers: {},
  data: { code: 200, success: true, message: 'ok', data: [] },
  config,
  request: { responseType: 'json' },
})

describe('request.ts pending 管理', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('同 key 的前一个请求结算后，不会清除后一个请求的记录', async () => {
    const { service } = await load()
    const onRequest = service.interceptors.request.onFulfilled!
    const onSuccess = service.interceptors.response.onFulfilled!
    const onError = service.interceptors.response.onRejected!

    const first = onRequest(requestConfig())
    expect(mocks.global.loading).toBe(true)

    const second = onRequest(requestConfig())
    expect(mocks.global.loading).toBe(true)

    // 同 key 去抖：先到者被取消
    expect(createdSources[0].cancel).toHaveBeenCalledTimes(1)

    // 先到者收尾不能关掉后到者的 loading
    await expect(
      onError({ __cancel: true, message: '请求被取消', config: first }),
    ).rejects.toThrow()
    expect(mocks.global.loading).toBe(true)

    await onSuccess(successResponse(second))
    expect(mocks.global.loading).toBe(false)
  })

  it('不同 key 的并发请求互相独立，全部结束才关闭 loading', async () => {
    const { service } = await load()
    const onRequest = service.interceptors.request.onFulfilled!
    const onSuccess = service.interceptors.response.onFulfilled!

    const a = onRequest(requestConfig({ data: { current: 1 } }))
    const b = onRequest(requestConfig({ data: { current: 2 } }))
    expect(mocks.global.loading).toBe(true)

    await onSuccess(successResponse(a))
    expect(mocks.global.loading).toBe(true)

    await onSuccess(successResponse(b))
    expect(mocks.global.loading).toBe(false)
  })

  it('skipGlobalLoading 的请求不点亮全局 loading，也不影响他人', async () => {
    const { service } = await load()
    const onRequest = service.interceptors.request.onFulfilled!
    const onSuccess = service.interceptors.response.onFulfilled!

    const silent = onRequest(requestConfig({ skipGlobalLoading: true }))
    expect(mocks.global.loading).toBe(false)

    const tracked = onRequest(requestConfig({ data: { current: 9 } }))
    expect(mocks.global.loading).toBe(true)

    await onSuccess(successResponse(silent))
    expect(mocks.global.loading).toBe(true)

    await onSuccess(successResponse(tracked))
    expect(mocks.global.loading).toBe(false)
  })

  it('cancelAllPendingRequests 清空全部记录并复位 loading', async () => {
    const { mod, service } = await load()
    const onRequest = service.interceptors.request.onFulfilled!

    onRequest(requestConfig({ data: { current: 1 } }))
    onRequest(requestConfig({ data: { current: 2 } }))
    expect(mocks.global.loading).toBe(true)

    mod.cancelAllPendingRequests()
    expect(mocks.global.loading).toBe(false)
  })

  describe('日志脱敏', () => {
    const spyLog = () => vi.spyOn(console, 'log').mockImplementation(() => {})

    afterEach(() => {
      vi.restoreAllMocks()
    })

    it('敏感接口只打印 URL，不打印含 Authorization 头的 config', async () => {
      const log = spyLog()
      const { service } = await load()
      const onRequest = service.interceptors.request.onFulfilled!

      onRequest(requestConfig({ url: '/api/v1/auth/login', method: 'post', data: { password: 'x' } }))

      // 只打印一个参数（label），不带 config 对象
      expect(log).toHaveBeenCalledTimes(1)
      expect(log.mock.calls[0]).toHaveLength(1)
      expect(String(log.mock.calls[0][0])).toContain('/api/v1/auth/login')
    })

    it('普通接口会打印完整 config 以便调试', async () => {
      const log = spyLog()
      const { service } = await load()
      const onRequest = service.interceptors.request.onFulfilled!

      onRequest(requestConfig({ url: '/api/v1/channels', method: 'get' }))

      expect(log).toHaveBeenCalledTimes(1)
      expect(log.mock.calls[0]).toHaveLength(2)
    })

    it('响应日志同样对敏感接口脱敏', async () => {
      const log = spyLog()
      const { service } = await load()
      const onRequest = service.interceptors.request.onFulfilled!
      const onSuccess = service.interceptors.response.onFulfilled!

      const config = onRequest(
        requestConfig({ url: '/api/v1/auth/login', method: 'post', data: { password: 'x' } }),
      )
      log.mockClear()

      await onSuccess(successResponse(config))

      expect(log).toHaveBeenCalledTimes(1)
      expect(log.mock.calls[0]).toHaveLength(1)
    })
  })
})
