import type { DeviceOverview, DeviceRelation } from '@/types/deviceCenter'

export interface TopologyLayoutMetrics {
  nodeWidth: number
  nodeHeight: number
  columnGap: number
  rowGap: number
  padding: number
}

const sortIds = (ids: number[]) => [...new Set(ids)].sort((a, b) => a - b)

function pickHubMeter(devices: DeviceOverview[]): number | null {
  const meters = devices.filter((d) => d.kind === 'meter')
  return meters.length === 1 ? meters[0].instance_id : null
}

/** 沿保存拓扑的有向边，以唯一 Meter 为 depth=0，上游为负层、下游为正层。 */
function assignDepthFromHub(
  hubId: number,
  ids: number[],
  relations: DeviceRelation[],
): Map<number, number> {
  const idSet = new Set(ids)
  const depth = new Map<number, number>([[hubId, 0]])
  const queue = [hubId]

  while (queue.length) {
    const current = queue.shift()!
    const currentDepth = depth.get(current) ?? 0
    for (const edge of relations) {
      if (edge.target === current && idSet.has(edge.source) && !depth.has(edge.source)) {
        depth.set(edge.source, currentDepth - 1)
        queue.push(edge.source)
      }
      if (edge.source === current && idSet.has(edge.target) && !depth.has(edge.target)) {
        depth.set(edge.target, currentDepth + 1)
        queue.push(edge.target)
      }
    }
    queue.sort((a, b) => a - b)
  }

  return depth
}

/** CloudEMS `createReadonlyTopologyLayout`：有向拓扑序 + 分层（无唯一 Meter 时）。 */
function assignDepthDirected(
  ids: number[],
  relations: DeviceRelation[],
  nodeOrder: Map<number, number>,
): Map<number, number> {
  const idSet = new Set(ids)
  const indegree = new Map(ids.map((id) => [id, 0]))
  const outgoing = new Map<number, number[]>()
  for (const id of ids) outgoing.set(id, [])

  for (const edge of relations) {
    if (!idSet.has(edge.source) || !idSet.has(edge.target) || edge.source === edge.target) continue
    indegree.set(edge.target, (indegree.get(edge.target) ?? 0) + 1)
    outgoing.get(edge.source)!.push(edge.target)
  }

  for (const [id, targets] of outgoing) {
    outgoing.set(
      id,
      sortIds(targets).sort((a, b) => (nodeOrder.get(a) ?? 0) - (nodeOrder.get(b) ?? 0) || a - b),
    )
  }

  const roots = sortIds(ids.filter((id) => (indegree.get(id) ?? 0) === 0))
  const queue = roots.length ? [...roots] : [ids[0]]
  const depth = new Map<number, number>()
  queue.forEach((id) => depth.set(id, 0))
  const visited = new Set<number>()
  const indegreeWork = new Map(indegree)

  while (queue.length) {
    const current = queue.shift()
    if (current === undefined) continue
    visited.add(current)
    for (const target of outgoing.get(current) ?? []) {
      depth.set(target, Math.max(depth.get(target) ?? 0, (depth.get(current) ?? 0) + 1))
      const nextIndegree = (indegreeWork.get(target) ?? 1) - 1
      indegreeWork.set(target, nextIndegree)
      if (nextIndegree === 0) queue.push(target)
    }
    queue.sort((a, b) => (nodeOrder.get(a) ?? 0) - (nodeOrder.get(b) ?? 0) || a - b)
  }

  const maxDepth = Math.max(0, ...depth.values())
  for (const id of ids) {
    if (!visited.has(id)) depth.set(id, maxDepth + 1)
  }
  return depth
}

export function layoutDeviceTopology(
  devices: DeviceOverview[],
  relations: DeviceRelation[],
  metrics: TopologyLayoutMetrics,
): Record<number, { x: number; y: number }> {
  const { nodeWidth, nodeHeight, columnGap, rowGap, padding } = metrics
  if (!devices.length) return {}

  const nodeOrder = new Map(devices.map((d, index) => [d.instance_id, index]))
  const ids = devices.map((d) => d.instance_id)
  const hubId = pickHubMeter(devices)

  let depth = hubId !== null ? assignDepthFromHub(hubId, ids, relations) : new Map<number, number>()
  if (hubId !== null) {
    const maxDepth = Math.max(0, ...depth.values())
    for (const id of ids) {
      if (!depth.has(id)) depth.set(id, maxDepth + 1)
    }
  } else {
    depth = assignDepthDirected(ids, relations, nodeOrder)
  }

  const maxDepth = Math.max(...ids.map((id) => depth.get(id) ?? 0))
  const children = new Map(ids.map((id) => [id, [] as number[]]))
  const roots: number[] = []
  for (const id of ids) {
    const candidates = relations
      .flatMap((edge) =>
        edge.source === id ? [edge.target] : edge.target === id ? [edge.source] : [],
      )
      .filter((other) => depth.has(other) && depth.get(other)! < depth.get(id)!)
      .sort(
        (a, b) =>
          depth.get(b)! - depth.get(a)! || (nodeOrder.get(a) ?? 0) - (nodeOrder.get(b) ?? 0),
      )
    const parent = candidates[0]
    if (parent === undefined) roots.push(id)
    else children.get(parent)!.push(id)
  }
  const spans = new Map<number, number>()
  const span = (id: number): number => {
    if (spans.has(id)) return spans.get(id)!
    const branch = children.get(id)!
    const width = branch.length
      ? branch.reduce((sum, child) => sum + span(child), 0) + (branch.length - 1) * columnGap
      : nodeWidth
    spans.set(id, width)
    return width
  }
  const positions: Record<number, { x: number; y: number }> = {}
  const place = (id: number, left: number) => {
    positions[id] = {
      x: left + (span(id) - nodeWidth) / 2,
      y: padding + (maxDepth - depth.get(id)!) * (nodeHeight + rowGap),
    }
    let x = left
    for (const child of children.get(id)!) {
      place(child, x)
      x += span(child) + columnGap
    }
  }
  let left = padding
  for (const root of roots) {
    place(root, left)
    left += span(root) + columnGap
  }
  // Center shared devices between their lower neighbors without moving through peers.
  for (const id of [...ids].sort((a, b) => depth.get(a)! - depth.get(b)!)) {
    const parents = [
      ...new Set(
        relations.flatMap((edge) =>
          edge.source === id ? [edge.target] : edge.target === id ? [edge.source] : [],
        ),
      ),
    ].filter((other) => depth.has(other) && depth.get(other)! < depth.get(id)!)
    if (!parents.length) continue
    if (parents.length === 1 && children.get(parents[0])!.length !== 1) continue
    const desired = parents.reduce((sum, parent) => sum + positions[parent].x, 0) / parents.length
    const peers = ids.filter((other) => other !== id && depth.get(other) === depth.get(id))
    const lower = Math.max(
      padding,
      ...peers
        .filter((other) => positions[other].x < positions[id].x)
        .map((other) => positions[other].x + nodeWidth + columnGap),
    )
    const upper = Math.min(
      Infinity,
      ...peers
        .filter((other) => positions[other].x > positions[id].x)
        .map((other) => positions[other].x - nodeWidth - columnGap),
    )
    positions[id].x = Math.max(lower, Math.min(upper, desired))
  }
  return positions
}
