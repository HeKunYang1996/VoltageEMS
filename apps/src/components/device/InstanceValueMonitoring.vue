<template>
  <div class="instance-monitoring">
    <div class="instance-monitoring__toolbar">
      <span v-if="channelIds.length">Channels ({{ channelIds.length }}):</span>
      <el-select
        v-if="channelIds.length"
        v-model="selectedChannelId"
        aria-label="Device channel"
        fit-input-width
      >
        <el-option v-for="id in channelIds" :key="id" :label="`Channel #${id}`" :value="id" />
      </el-select>
      <el-button :loading="loading" @click="refresh">Refresh</el-button>
    </div>
    <el-alert
      v-if="!connected"
      title="Real-time connection disconnected. Live channel values are unavailable."
      type="warning"
      :closable="false"
      show-icon
    />
    <LoadingBg :loading="loading">
      <el-empty
        v-if="error"
        :image="''"
        description="Unable to load device channels. Please refresh to try again."
      />
      <el-empty
        v-else-if="!loading && !channelIds.length"
        description="No enabled measurement channels are mapped to this device."
      />
      <el-empty
        v-else-if="!loading && !leftTableData.length && !rightTableData.length"
        description="This channel has no telemetry or signal points."
      />
      <DeviceMonitoringTable
        v-else
        :left-table-data="leftTableData"
        :right-table-data="rightTableData"
      />
    </LoadingBg>
  </div>
</template>

<script setup lang="ts">
import LoadingBg from '@/components/common/LoadingBg.vue'
import DeviceMonitoringTable from '@/components/device/DeviceMonitoringTable.vue'
import { useInstanceChannelMonitoring } from '@/composables/useInstanceChannelMonitoring'

const props = defineProps<{ instanceIds: number[] }>()
const {
  channelIds,
  selectedChannelId,
  leftTableData,
  rightTableData,
  loading,
  error,
  connected,
  refresh,
} = useInstanceChannelMonitoring(() => props.instanceIds)
</script>

<style scoped lang="scss">
.instance-monitoring {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
.instance-monitoring > .loading-bg {
  flex: 1;
  height: auto;
  min-height: 0;
}
.instance-monitoring__toolbar {
  display: flex;
  justify-content: flex-end;
  align-items: center;
  flex-wrap: wrap;
  gap: 0.16rem;
  padding-bottom: 0.1rem;
  color: var(--vt-text-primary);
  font-size: 0.14rem;
}
.instance-monitoring__toolbar .el-select {
  width: 1.8rem;
}
.instance-monitoring > .el-alert {
  flex-shrink: 0;
  margin-bottom: 0.12rem;
}
</style>
