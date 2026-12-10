import { defineComponent, h } from 'vue'
import { mount } from '@vue/test-utils'
import { describe, it, expect, vi, beforeEach } from 'vitest'
import { useTableData, type TableConfig } from '../useTableData'

vi.mock('@/utils/request', () => ({
  Request: {
    get: vi.fn(),
    post: vi.fn(),
    delete: vi.fn(),
    download: vi.fn(),
  },
}))

vi.mock('element-plus', () => ({
  ElMessage: {
    success: vi.fn(),
    error: vi.fn(),
    warning: vi.fn(),
  },
  ElMessageBox: {
    confirm: vi.fn(),
  },
}))

describe('useTableData', () => {
  const mockConfig = {
    listUrl: '/test/list',
    defaultPageSize: 20,
    deleteUrl: '/test/delete/{id}',
  }

  const mountComposable = (onSetup?: (api: ReturnType<typeof useTableData>) => void, config: TableConfig = mockConfig) => {
    const Host = defineComponent({
      setup() {
        const api = useTableData(config)
        onSetup?.(api)
        return () => h('div')
      },
    })

    return mount(Host)
  }

  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('should initialize with default values', async () => {
    const { Request } = await import('@/utils/request')
    vi.mocked(Request.get).mockResolvedValue({
      success: true,
      data: { list: [], total: 0 },
    })

    let api!: ReturnType<typeof useTableData>
    const wrapper = mountComposable((exposed) => {
      api = exposed
    })
    await Promise.resolve()

    expect(api.loading.value).toBe(false)
    expect(api.tableData.value).toEqual([])
    expect(api.pagination.page).toBe(1)
    expect(api.pagination.pageSize).toBe(20)
    expect(api.pagination.total).toBe(0)

    wrapper.unmount()
  })

  it('should fetch table data successfully', async () => {
    const mockResponse = {
      success: true,
      data: {
        list: [{ id: 1, name: 'test' }],
        total: 1,
      },
    }

    const { Request } = await import('@/utils/request')
    vi.mocked(Request.get).mockResolvedValue(mockResponse)

    let api!: ReturnType<typeof useTableData>
    const wrapper = mountComposable((exposed) => {
      api = exposed
    })
    await api.fetchTableData()

    expect(api.tableData.value).toEqual([{ id: 1, name: 'test' }])
    expect(api.pagination.total).toBe(1)
    expect(Request.get).toHaveBeenCalledWith('/test/list', expect.any(Object))

    wrapper.unmount()
  })

  it('should include filters in query params when fetching data', async () => {
    const mockResponse = {
      success: true,
      data: { list: [], total: 0 },
    }

    const { Request } = await import('@/utils/request')
    vi.mocked(Request.get).mockResolvedValue(mockResponse)

    let api!: ReturnType<typeof useTableData>
    const wrapper = mountComposable((exposed) => {
      api = exposed
    })
    api.filters.status = 'active'
    await api.fetchTableData(true)

    expect(Request.get).toHaveBeenCalledWith(
      '/test/list',
      expect.objectContaining({
        status: 'active',
        page: 1,
      }),
    )

    wrapper.unmount()
  })

  it('should handle pagination changes', async () => {
    const mockResponse = {
      success: true,
      data: { list: [], total: 0 },
    }

    const { Request } = await import('@/utils/request')
    vi.mocked(Request.get).mockResolvedValue(mockResponse)

    let api!: ReturnType<typeof useTableData>
    const wrapper = mountComposable((exposed) => {
      api = exposed
    })

    await api.handlePageChange(2)
    expect(Request.get).toHaveBeenCalledWith('/test/list', expect.objectContaining({ page: 2 }))

    await api.handlePageSizeChange(50)
    expect(Request.get).toHaveBeenCalledWith(
      '/test/list',
      expect.objectContaining({ page: 1, page_size: 50 }),
    )

    wrapper.unmount()
  })

  it('should handle delete row', async () => {
    const mockResponse = { success: true }
    const { Request } = await import('@/utils/request')
    vi.mocked(Request.delete).mockResolvedValue(mockResponse)
    const { ElMessageBox } = await import('element-plus')
    vi.mocked(ElMessageBox.confirm).mockResolvedValue('confirm' as any)

    let api!: ReturnType<typeof useTableData>
    const wrapper = mountComposable((exposed) => {
      api = exposed
    })
    const result = await api.deleteRow('1')
    await Promise.resolve()
    await Promise.resolve()

    expect(result).toBe(false)
    expect(ElMessageBox.confirm).toHaveBeenCalled()
    expect(Request.delete).toHaveBeenCalledWith('/test/delete/1')

    wrapper.unmount()
  })

  it('should clear filters and keyword when reloading filters', async () => {
    const mockResponse = {
      success: true,
      data: { list: [], total: 0 },
    }

    const { Request } = await import('@/utils/request')
    vi.mocked(Request.get).mockResolvedValue(mockResponse)

    let api!: ReturnType<typeof useTableData>
    const wrapper = mountComposable((exposed) => {
      api = exposed
    })
    api.filters.status = 'active'

    api.reloadFilters()

    expect(Request.get).toHaveBeenCalledWith(
      '/test/list',
      expect.objectContaining({
        page: 1,
      }),
    )
    expect(api.filters.status).toBeNull()
    expect(api.queryParams.keyword).toBe('')

    wrapper.unmount()
  })
  it('keeps the device scope on reload, pagination and export until explicitly cleared', async () => {
    const { Request } = await import('@/utils/request')
    vi.mocked(Request.get).mockResolvedValue({ success: true, code: 200, message: '', data: { list: [], total: 0 } })
    let id: number | null = 2
    let api!: ReturnType<typeof useTableData>
    const wrapper = mountComposable((value) => { api = value }, {
      ...mockConfig,
      enableExport: true,
      exportUrl: '/test/export',
      fixedParams: () => id === null ? {} : { service_type: 'inst', channel_id: id },
    })
    api.filters.warning_level = 1
    api.reloadFilters()
    await Promise.resolve()
    expect(Request.get).toHaveBeenLastCalledWith('/test/list', expect.objectContaining({
      service_type: 'inst', channel_id: 2,
    }))
    expect(Request.get).toHaveBeenLastCalledWith('/test/list', expect.not.objectContaining({ warning_level: 1 }))
    api.handlePageChange(3)
    await Promise.resolve()
    expect(Request.get).toHaveBeenLastCalledWith('/test/list', expect.objectContaining({ page: 3, channel_id: 2 }))
    await api.exportData('alarms.csv')
    expect(Request.download).toHaveBeenCalledWith('/test/export', expect.objectContaining({
      service_type: 'inst', channel_id: 2,
    }), 'alarms.csv')
    id = null
    await api.fetchTableData(true)
    expect(Request.get).toHaveBeenLastCalledWith('/test/list', expect.not.objectContaining({ channel_id: 2 }))
    wrapper.unmount()
  })

  it('ignores old scope responses and errors after a newer request starts', async () => {
    const { Request } = await import('@/utils/request')
    let finishOld!: (value: any) => void
    let failOld!: (reason: Error) => void
    vi.mocked(Request.get).mockImplementationOnce(() => new Promise((resolve, reject) => {
      finishOld = resolve
      failOld = reject
    }))
    let api!: ReturnType<typeof useTableData>
    const wrapper = mountComposable((value) => { api = value })
    vi.mocked(Request.get).mockResolvedValue({ success: true, code: 200, message: '', data: { list: [{ id: 2 }], total: 1 } })
    await api.fetchTableData(true)
    finishOld({ success: true, data: { list: [{ id: 99 }], total: 99 } })
    await Promise.resolve()
    expect(api.tableData.value).toEqual([{ id: 2 }])
    expect(api.pagination.total).toBe(1)
    vi.mocked(Request.get).mockImplementationOnce(() => new Promise((_resolve, reject) => { failOld = reject }))
    const oldRequest = api.fetchTableData()
    await api.fetchTableData(true)
    failOld(new Error('Earlier scope was cancelled'))
    await oldRequest
    expect(api.tableData.value).toEqual([{ id: 2 }])
    expect(api.loading.value).toBe(false)
    wrapper.unmount()
  })

})
