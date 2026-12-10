// // 设备配置相关类型定义

// // 关联点类型
// export interface RelatedPoint {
//   id: number
//   name: string
//   type: string
// }

// // 量测属性类型
// export interface MeasurementProperty {
//   id: number
//   name: string
//   dataType: string
//   unit: string
//   defaultValue: string
//   required: boolean
//   relatedPoints: RelatedPoint[]
// }

// // 控制属性类型
// export interface ControlProperty {
//   id: number
//   name: string
//   dataType: string
//   controlType: string
//   unit: string
//   defaultValue: string
//   required: boolean
//   relatedPoints: RelatedPoint[]
// }

// // 设备模型类型
// export interface Model {
//   id: number
//   name: string
//   description: string
//   measurementProperties: MeasurementProperty[]
//   controlProperties: ControlProperty[]
//   activePropertyTab: string // 用于控制属性标签页的激活状态
//   originalMeasurementData?: MeasurementProperty[] // 量测属性原始数据备份
//   originalControlData?: ControlProperty[] // 控制属性原始数据备份
//   isEditingMeasurement?: boolean
//   isEditingControl?: boolean
// }

// // 模型表单类型
// export interface ModelForm {
//   name: string
//   description: string
// }

// // 对话框暴露类型
// export interface DialogExpose {
//   dialogVisible: boolean
// }

// // 属性类型
// export interface property {
//   id: number
//   name: string
//   dataType: string
//   unit: string
//   defaultValue: string
//   required: boolean
//   controlType?: string
//   relatedPoints: RelatedPoint[]
// }

// // 组件Props类型
// export interface Props {
//   properties: property[]
//   isEditing: boolean
//   onUpdate: (properties: property[]) => void
// }
export interface DeviceInstanceBasic {
  instance_id: number
  instance_name: string
  product_name: string
}
export interface DeviceInstanceListItem {
  id: number
  name: string
  product_name: string
}

export interface DeviceInstanceListResponse {
  list: DeviceInstanceListItem[]
  count?: number
}
export interface AddDeviceInstanceDetail {
  instance_name: string
  product_name: string
  properties: {
    [key: string]: string | number
  }
}
export interface DeviceInstanceDetail extends DeviceInstanceBasic {
  properties: {
    [key: string]: string | number
  }
}
export interface DeviceInstanceDetailResponse {
  instance: DeviceInstanceDetail
}
// 量测配置信息
export interface MeasurementConfig {
  id: string
  name: string
  value: string | number
  config: {
    channelName: string
    channelType: string
    point: string
    setting: boolean
  }
}

// 动作配置信息
export interface ActionConfig {
  id: string
  name: string
  config: {
    channelName: string
    channelType: string
    point: string
    setting: boolean
  }
}
export interface InstanceMappingItem {
  channel: {
    four_remote: string
    id: number
    point_id: number
  }
  description: string
  enabled: boolean
  point_id: number
}
export interface InstanceMappingList {
  measurement: InstanceMappingItem[]
  action: InstanceMappingItem[]
}
// 产品选项
export interface ProductOption {
  value: string
  label: string
}

/** 枚举选项：key/label 来自产品定义，value 是实例配置的设备实际值（模板中通常为空字符串）。 */
export interface PointEnumOption {
  key: string
  label: string
  value: string
}

/** 测量点展示标记，均为字符串标志（"true"/"false"）。 */
export interface PointMeasurementAttr {
  monitorVisible?: string
  isDisplay?: string | boolean
  displayGroup?: string
  [key: string]: unknown
}

/** 点位通用的类型与枚举元数据，type 为 "enum" 时 enumData 有效。 */
export interface PointTypeMeta {
  type?: string
  enumData?: PointEnumOption[]
}

/** POST /api/instances/{id}/action：value 与 enum_key 二选一。 */
export type ExecuteActionRequest =
  | { point_id: string; value: string | number }
  | { point_id: string; enum_key: string | number }

export interface ExecuteActionResponse {
  message: string
  instance_id: number
  point_id: string
  value: number
}

// 产品列表
export interface ProductListItem {
  product_name: string
  displayName?: string | null
  /** 产品分类，例如 Three_Phase_PCS 的 type 是 PCS，PV_Group 的 type 是 PV。 */
  type?: string | null
  parent_name?: string | null
}
export interface ProductListResponse {
  count: number
  products: ProductListItem[]
}
export interface InstancePointRouting {
  channel_id: number | null
  channel_point_id: number | null
  channel_type: 'T' | 'S' | 'C' | 'A' | null
  enabled: boolean
  channel_name?: string | null
  channel_point_name?: string | null
}
//点位信息
export interface InstancePointItem extends PointTypeMeta {
  name: string
  unit: string | null
  description?: string | null
  routing?: InstancePointRouting
}

export interface InstanceActionItem extends InstancePointItem {
  action_id: number
}
export interface InstanceMeasurementItem extends InstancePointItem {
  measurement_id: number
  attr?: PointMeasurementAttr | null
}
export interface InstancePropertyItem extends InstancePointItem {
  property_id: number
}
export interface InstancePointList {
  actions: InstanceActionItem[]
  measurements: InstanceMeasurementItem[]
  properties: InstancePropertyItem[]
}
