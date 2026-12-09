/** Resolve local illustrations and existing product-lib image filenames. */
const IMAGE_ASSETS = import.meta.glob(['../assets/images/*', '../assets/images/products/*.svg'], {
  eager: true,
  import: 'default',
  query: '?url',
}) as Record<string, string>

export function getProductInstanceImageUrl(imageName?: string): string | undefined {
  if (!imageName) return undefined
  const normalizedImageName = imageName.split('/').pop() ?? imageName
  return (
    IMAGE_ASSETS[`../assets/images/products/${normalizedImageName}`] ??
    IMAGE_ASSETS[`../assets/images/${normalizedImageName}`]
  )
}
