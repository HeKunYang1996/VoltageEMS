<template>
  <div class="device-actions">
    <el-alert v-if="error" title="Device actions unavailable" type="error" :closable="false" />
    <LoadingBg :loading="loading">
      <template v-if="actions.length">
        <p class="device-actions__note">
          <el-icon><InfoFilled /></el-icon>
          The device state is confirmed by its monitoring data after a command is sent.
        </p>
        <ul class="device-actions__list">
          <li v-for="action in actions" :key="action.action_id" class="device-actions__item">
            <div class="device-actions__name">
              <strong>{{ action.name }}:</strong>
              <small v-if="action.unit && !isEnumPoint(action)">{{ action.unit }}</small>
            </div>
            <div v-if="isEnumPoint(action)" class="device-actions__options">
              <el-tooltip
                v-for="option in action.enumData ?? []"
                :key="option.key"
                :content="
                  isEnumOptionConfigured(option)
                    ? `Device value: ${option.value}`
                    : 'Device value not configured'
                "
                placement="top"
              >
                <span>
                  <el-button
                    :disabled="!isEnumOptionConfigured(option) || pendingId !== null"
                    :loading="pendingId === action.action_id && pendingKey === option.key"
                    @click="sendEnum(action, option)"
                  >
                    {{ option.label }}
                  </el-button>
                </span>
              </el-tooltip>
              <span v-if="!action.enumData?.length" class="device-actions__muted">
                No options defined
              </span>
            </div>
            <div v-else class="device-actions__numeric">
              <el-input-number
                v-model="numericValues[action.action_id]"
                :controls="false"
                placeholder="Value"
              />
              <el-button
                type="primary"
                :disabled="numericValues[action.action_id] == null || pendingId !== null"
                :loading="pendingId === action.action_id"
                @click="sendNumeric(action)"
              >
                Send
              </el-button>
            </div>
          </li>
        </ul>
      </template>
      <el-empty v-else-if="!loading && !error" description="No actions defined for this device" />
    </LoadingBg>
  </div>
</template>

<script setup lang="ts">
import { reactive, ref, watch } from 'vue'
import { ElMessage, ElMessageBox } from 'element-plus'
import { InfoFilled } from '@element-plus/icons-vue'
import LoadingBg from '@/components/common/LoadingBg.vue'
import { executeInstanceAction, getDeviceActions } from '@/api/deviceCenter'
import type {
  ExecuteActionRequest,
  InstanceActionItem,
  PointEnumOption,
} from '@/types/deviceConfiguration'
import { isEnumOptionConfigured, isEnumPoint } from '@/utils/pointEnum'

const props = defineProps<{
  instanceId: number
  instanceName: string
}>()

const actions = ref<InstanceActionItem[]>([])
const loading = ref(false)
const error = ref(false)
const pendingId = ref<number | null>(null)
const pendingKey = ref<string | null>(null)
const numericValues = reactive<Record<number, number | undefined>>({})

watch(
  () => props.instanceId,
  async (id, _, onCleanup) => {
    let cancelled = false
    onCleanup(() => {
      cancelled = true
    })
    actions.value = []
    error.value = false
    loading.value = true
    try {
      const result = await getDeviceActions(id)
      if (!cancelled) actions.value = result
    } catch {
      if (!cancelled) error.value = true
    } finally {
      if (!cancelled) loading.value = false
    }
  },
  { immediate: true },
)

async function confirmSend(action: InstanceActionItem, target: string): Promise<boolean> {
  try {
    await ElMessageBox.confirm(
      `Send "${target}" to ${action.name} of ${props.instanceName}?`,
      'Confirm Command',
      { type: 'warning', confirmButtonText: 'Send', cancelButtonText: 'Cancel' },
    )
    return true
  } catch {
    return false
  }
}

async function execute(action: InstanceActionItem, body: ExecuteActionRequest, key: string | null) {
  pendingId.value = action.action_id
  pendingKey.value = key
  try {
    const result = await executeInstanceAction(props.instanceId, body)
    ElMessage.success(`${action.name}: command sent (value ${result.value})`)
  } catch {
    // 422/503 messages are shown by the request layer; only the loading state ends here.
  } finally {
    pendingId.value = null
    pendingKey.value = null
  }
}

async function sendEnum(action: InstanceActionItem, option: PointEnumOption) {
  if (!(await confirmSend(action, option.label))) return
  await execute(action, { point_id: String(action.action_id), enum_key: option.key }, option.key)
}

async function sendNumeric(action: InstanceActionItem) {
  const value = numericValues[action.action_id]
  if (value == null) return
  const target = action.unit ? `${value} ${action.unit}` : String(value)
  if (!(await confirmSend(action, target))) return
  await execute(action, { point_id: String(action.action_id), value }, null)
}
</script>

<style scoped lang="scss">
.device-actions {
  min-width: 0;
  &__note {
    display: flex;
    align-items: center;
    gap: 0.08rem;
    margin: 0 0 0.1rem;
    color: var(--vt-text-secondary);
    font-size: clamp(12px, 0.12rem, 14px);
    line-height: 1.5;
  }
  &__list {
    display: flex;
    flex-direction: column;
    margin: 0;
    padding: 0;
    list-style: none;
    border: 1px solid var(--vt-border-color);
    border-radius: var(--vt-radius-sm);
    background: rgba(23, 35, 61, 0.28);
    overflow: hidden;
  }
  &__item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 0.16rem;
    min-height: max(0.64rem, 52px);
    padding: 0.12rem 0.2rem;
    border-bottom: 1px solid var(--vt-border-color);
    &:last-child {
      border-bottom: 0;
    }
  }
  &__name {
    display: flex;
    align-items: baseline;
    gap: 0.08rem;
    min-width: 0;
    strong {
      color: var(--vt-text-primary);
      font-size: clamp(14px, 0.15rem, 17px);
      font-weight: 500;
    }
    small {
      color: var(--vt-text-secondary);
      font-size: clamp(12px, 0.12rem, 14px);
    }
  }
  &__options,
  &__numeric {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.08rem;
    .el-button + .el-button {
      margin-left: 0;
    }
  }
  &__muted {
    color: var(--vt-text-secondary);
    font-size: clamp(12px, 0.12rem, 14px);
  }
}
</style>
