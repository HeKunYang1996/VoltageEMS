/**
 * 页面假数据开关：开发环境默认开启；生产构建需设置 `VITE_SAMPLE_DATA=true`。
 * 页面仍可用 `?data=live` 临时切回真实接口。
 */
export function isSampleDataEnabled(
  env: { DEV: boolean; VITE_SAMPLE_DATA?: string } = import.meta.env,
): boolean {
  return Boolean(env.DEV) || env.VITE_SAMPLE_DATA === 'true'
}
