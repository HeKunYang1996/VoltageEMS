<template>
  <div class="home">
    <!-- <EnergyBgCopy></EnergyBgCopy> -->
    <div class="home-left">
      <div class="home-left-top">
        <EnergyCard
          class="home-left-top-item"
          v-for="item in energyDashboardList"
          :key="item.id"
          :title="item.title"
          :icon="item.icon"
          :value="item.value"
          :unit="item.unit"
        />
      </div>
      <div class="home-left-middle">
        <!-- <img :src="tuopuSvg" alt="">
          -->
        <HomeBg :data="tuopuData"></HomeBg>
      </div>
      <div class="home-left-bottom">
        <div class="home-left-LineChart">
          <ModuleCard class="vt-module-panel" title="Power Curve">
            <div v-if="historyState !== 'ready'" class="home-chart-empty">{{ historyNotice }}</div>
            <LineChart
              v-else
              :xAxiosOption="xAxiosOption"
              :yAxiosOption="lineChartYAxiosOption"
              :series="lineChartSeries"
              :area-opacity="0"
            />
          </ModuleCard>
        </div>
        <div class="home-left-EnergyChart">
          <ModuleCard class="vt-module-panel" title="Energy Chart">
            <div v-if="historyState !== 'ready'" class="home-chart-empty">{{ historyNotice }}</div>
            <StackedBarChart
              v-else
              :xAxiosOption="xAxiosOption"
              :yAxiosOption="yAxiosOption"
              :series="energySeries"
            />
          </ModuleCard>
        </div>
      </div>
    </div>
    <div class="home-right">
      <div class="home-station">
        <ModuleCard class="vt-module-panel" title="Station Information">
          <div class="home-stationList">
            <div v-for="item in stationInfoList" :key="item.id" class="home-stationItem">
              <EnergyCard
                :title="item.title"
                :icon="item.icon"
                :value="item.value"
                :unit="item.unit"
              />
            </div>
          </div>
        </ModuleCard>
      </div>
      <div class="home-device">
        <HomeDeviceHealth class="vt-module-panel" />
      </div>
      <div class="home-alarms">
        <ModuleCard class="vt-module-panel" title="Alarm Information">
          <div
            class="home-alarmsList"
            @touchstart="handleAlarmTouchStart"
            @touchmove="handleAlarmTouchMove"
            @touchend="handleAlarmTouchEnd"
          >
            <div v-if="alarmPullDistance > 0" class="home-alarmsRefreshHint">
              {{
                refreshingAlarms
                  ? 'Refreshing...'
                  : alarmPullDistance >= ALARM_PULL_TRIGGER
                    ? 'Release to refresh'
                    : 'Pull to refresh'
              }}
            </div>
            <div class="home-alarmsItem" v-for="item in alarmInfoList" :key="item.id">
              <div class="alarms__item-name" :title="item.deviceName">{{ item.deviceName }}</div>
              <img
                v-if="item.alarmLevel == 'Critical Alarm'"
                :src="alarmL1"
                class="alarms__item-icon"
              />
              <img
                v-else-if="item.alarmLevel == 'Warning Alarm'"
                :src="alarmL2"
                class="alarms__item-icon"
              />
              <img
                v-else-if="item.alarmLevel == 'Info Alarm'"
                :src="alarmL3"
                class="alarms__item-icon"
              />
              <div class="alarms__item-msg" :title="item.alarmMsg">{{ item.alarmMsg }}</div>
            </div>
            <div v-if="!alarmInfoList.length" class="home-alarmsEmpty">
              {{
                refreshingAlarms
                  ? 'Loading alarms...'
                  : alarmLoadState === 'ready'
                    ? 'No current alarms'
                    : 'Alarm data unavailable'
              }}
            </div>
          </div>
        </ModuleCard>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import type { EnergyCard } from '@/types/home'
import { HOMEPAGE_POINT_IDS } from '@/types/home'
import useWebSocket from '@/composables/useWebSocket'
import { formatNumber, parseSampleTimestamp } from '@/utils/common'

import ModuleCard from '@/components/card/ModuleCard.vue'
import StackedBarChart from '@/components/charts/StackedBarChart.vue'
import LineChart from '@/components/charts/lineChart.vue'
import { batchQueryHistory } from '@/api/Statistic/overview'
import dayjs from 'dayjs'
import { getRecentHoursRange } from '@/utils/date'
import { useEnergyStatistics } from '@/composables/useEnergyStatistics'
import {
  buildBatchQueryRequest,
  buildStatisticChartData,
  historyQueryMetaFromResponse,
  statisticRequests,
} from '@/utils/energyStatistics'
import { getCurrentAlarms } from '@/api/alarm'
import type { CurrentAlarmData } from '@/types/alarm'
import type { AlarmMessage } from '@/types/websocket'
import { computed, onMounted, onUnmounted, reactive, ref, watch } from 'vue'
import { useRoute } from 'vue-router'
import wsManager from '@/utils/websocket'
import { isSampleDataEnabled } from '@/utils/sampleData'
import { isHomepageDemoMode } from '@/composables/useHomepageDemo'
import {
  buildDemoAlarms,
  buildDemoChartData,
  DEMO_STATION_RATINGS,
  snapshotToPointUpdates,
} from '@/mocks/homepageDemo'

import alarmL1 from '@/assets/icons/home-alarm-L1.svg'
import alarmL2 from '@/assets/icons/home-alarm-L2.svg'
import alarmL3 from '@/assets/icons/home-alarm-L3.svg'

import PVEnergy from '@/assets/icons/icon-pv-energy.svg'
import DieselEnergy from '@/assets/icons/icon-diesel-energy.svg'
import EnergyUsed from '@/assets/icons/icon-energy-used.svg'
import SavingBilling from '@/assets/icons/icon-saving-billing.svg'
import ESSEnergyIcon from '@/assets/icons/icon-ess-energy.svg'

import HomeBg from './HomeBg.vue'
import HomeDeviceHealth from './HomeDeviceHealth.vue'

/** imgurl 到图标路径（Energy Card / Station 使用，拓扑图与 Device 无视 imgurl） */
const ICON_BY_IMGURL: Record<string, string> = {
  'icon-pv-energy': PVEnergy,
  'icon-diesel-energy': DieselEnergy,
  'icon-energy-used': EnergyUsed,
  'icon-saving-billing': SavingBilling,
  'icon-ess-energy': ESSEnergyIcon,
}
const iconGlob = import.meta.glob<{ default: string }>('@/assets/icons/*.svg', { eager: true })
for (const [path, mod] of Object.entries(iconGlob)) {
  const m = path.match(/([^/\\]+)\.svg$/)
  const url = (mod?.default ?? (mod as any)) as string
  if (m && typeof url === 'string') ICON_BY_IMGURL[m[1]] = url
}
function getIconByImgurl(imgurl?: string): string {
  if (!imgurl) return PVEnergy
  return ICON_BY_IMGURL[imgurl] ?? PVEnergy
}

/** 点位存储：id -> { id, name, value, unit, imgurl }，由 homepage_batch 推送更新 */
interface PointInfo {
  id: number
  name: string
  values: number | null
  unit: string
  imgurl?: string
}
const pointStore = reactive<Record<number, PointInfo>>({})
const route = useRoute()
const sampleMode = computed(
  () => isHomepageDemoMode() || (isSampleDataEnabled() && route.query.data !== 'live'),
)
const sampleFixture = buildDemoChartData()

/** 无数据时展示 '-'，有数据时限制最多三位小数 */
function displayValue(v: string | number | null | undefined): string {
  if (v === null || v === undefined) return '-'
  return formatNumber(v)
}
/** Energy Card / Station 点位默认 name/unit（无 WebSocket 数据时的占位） */
const HOMEPAGE_POINT_DEFAULTS: Record<number, { name: string; unit: string; imgurl?: string }> = {
  1: { name: 'PV Energy', unit: 'kWh', imgurl: 'icon-pv-energy' },
  2: { name: 'DG Energy', unit: 'kWh', imgurl: 'icon-diesel-energy' },
  3: { name: 'Energy Used', unit: 'kWh', imgurl: 'icon-energy-used' },
  4: { name: 'Saving Billing', unit: '$', imgurl: 'icon-saving-billing' },
  5: { name: 'PV Power', unit: 'kW', imgurl: 'icon-pv-energy' },
  6: { name: 'Diesel generator power', unit: 'kW', imgurl: 'icon-diesel-energy' },
  7: { name: 'ESS Power', unit: 'kW', imgurl: 'icon-ess-energy' },
  8: { name: 'P', unit: 'kW' },
  9: { name: 'U', unit: 'V' },
  10: { name: 'P', unit: 'kW' },
  11: { name: 'U', unit: 'V' },
  12: { name: 'P', unit: 'kW' },
  13: { name: 'U', unit: 'V' },
  14: { name: 'P', unit: 'kW' },
  15: { name: 'P', unit: 'kW' },
  16: { name: 'P', unit: 'kW' },
  17: { name: 'Oil', unit: '%' },
  18: { name: 'P', unit: 'kW' },
  19: { name: 'SOC', unit: '%' },
}

/** Energy Card：id 1-4 */
const energyDashboardList = computed<EnergyCard[]>(() =>
  HOMEPAGE_POINT_IDS.energyCard.map((id) => {
    const p = pointStore[id]
    const def = HOMEPAGE_POINT_DEFAULTS[id]
    return {
      id,
      title: p?.name ?? def?.name,
      icon: getIconByImgurl(p?.imgurl ?? def?.imgurl),
      value: displayValue(p?.values),
      unit: p?.unit ?? def?.unit,
    }
  }),
)

/** Rated station information is static in sample mode; live ratings await an API binding. */
const stationInfoList = computed<EnergyCard[]>(() =>
  DEMO_STATION_RATINGS.map((item) => ({
    id: item.id,
    title: item.name,
    icon: getIconByImgurl(item.icon),
    value: sampleMode.value ? displayValue(item.value) : '-',
    unit: item.unit,
  })),
)

// 拓朴图数据
const tuopuData = computed(() => {
  const { topology } = HOMEPAGE_POINT_IDS
  const fmt = (p: PointInfo | undefined, defaultName: string, defaultUnit: string) =>
    p
      ? {
          ...p,
          name: p.name ?? defaultName,
          rawValue: p.values,
          value: displayValue(p.values),
          unit: p.unit ?? defaultUnit,
        }
      : { id: undefined, name: defaultName, rawValue: null, value: '-' as const, unit: defaultUnit }
  return {
    pv: {
      P: fmt(
        pointStore[topology.pv.P],
        HOMEPAGE_POINT_DEFAULTS[14].name ?? '',
        HOMEPAGE_POINT_DEFAULTS[14].unit ?? '',
      ),
    },
    load: {
      P: fmt(
        pointStore[topology.load.P],
        HOMEPAGE_POINT_DEFAULTS[15].name ?? '',
        HOMEPAGE_POINT_DEFAULTS[15].unit ?? 'kW',
      ),
    },
    diesel: {
      p: fmt(
        pointStore[topology.diesel.p],
        HOMEPAGE_POINT_DEFAULTS[16].name ?? '',
        HOMEPAGE_POINT_DEFAULTS[16].unit ?? '',
      ),
      oil: fmt(
        pointStore[topology.diesel.oil],
        HOMEPAGE_POINT_DEFAULTS[17].name ?? '',
        HOMEPAGE_POINT_DEFAULTS[17].unit ?? '%',
      ),
    },
    ess: {
      p: fmt(
        pointStore[topology.ess.p],
        HOMEPAGE_POINT_DEFAULTS[18].name ?? '',
        HOMEPAGE_POINT_DEFAULTS[18].unit ?? 'kW',
      ),
      soc: fmt(
        pointStore[topology.ess.soc],
        HOMEPAGE_POINT_DEFAULTS[19].name ?? '',
        HOMEPAGE_POINT_DEFAULTS[19].unit ?? '%',
      ),
    },
  }
})

/** 应用 homepage_batch 推送数据*/
function applyHomepageBatch(data: {
  updates?: Array<{
    id: number
    name: string
    values?: number | null
    ts?: number | null
    unit: string
    imgurl?: string
  }>
}, sample = false) {
  const updates = data?.updates ?? []
  // Every batch is a full snapshot. Removed points must not retain old readings.
  Object.keys(pointStore).forEach((id) => {
    delete pointStore[Number(id)]
  })
  for (const u of updates) {
    pointStore[u.id] = {
      id: u.id,
      name: u.name,
      // A push timestamp is not a measurement timestamp. Initial SHM zeros have no sample.
      values:
        (sample || parseSampleTimestamp(u.ts) !== null) &&
        typeof u.values === 'number' &&
        Number.isFinite(u.values)
          ? u.values
          : null,
      unit: u.unit,
      imgurl: u.imgurl,
    }
  }
}

/** Homepage cards and topology always use backend custom bindings. */
watch(
  wsManager.status,
  (status) => {
    if (!sampleMode.value && status !== 'connected')
      Object.keys(pointStore).forEach((id) => {
        delete pointStore[Number(id)]
      })
  },
  { flush: 'sync' },
)
useWebSocket(
  {
    source: 'homepage',
    interval: 1000,
  },
  {
    onBatchDataUpdate: (data: any) => {
      if (!sampleMode.value && wsManager.status.value === 'connected' && Array.isArray(data?.updates)) {
        applyHomepageBatch(data)
      }
    },
    onAlarm: handleHomeAlarm,
  },
)

interface HomeAlarmItem {
  id: number | string
  deviceName: string
  alarmLevel: string
  alarmMsg: string
}

type HomeAlarmSource = CurrentAlarmData | AlarmMessage['data']

const alarmInfoList = ref<HomeAlarmItem[]>([])
const refreshingAlarms = ref(false)
const alarmLoadState = ref<'loading' | 'ready' | 'error'>('loading')
const alarmPullDistance = ref(0)
const alarmTouchStartY = ref<number | null>(null)
const ALARM_PULL_TRIGGER = 48
let alarmListVersion = 0
let alarmRequestVersion = 0
const alarmLevelText: Record<number, string> = {
  1: 'Critical Alarm',
  2: 'Warning Alarm',
  3: 'Info Alarm',
}

const toHomeAlarm = (alarm: HomeAlarmSource): HomeAlarmItem => {
  if ('warning_level' in alarm) {
    const pointName = alarm.point_name || `Point ${alarm.point_id}`
    const unit = alarm.unit || ''
    const value = alarm.current_value ?? '-'
    const threshold = alarm.threshold_value ?? '-'
    const fallbackMessage = `${pointName}: ${value}${unit} ${alarm.operator || ''} ${threshold}${unit} (Rule: ${alarm.rule_name || 'Alarm'})`

    return {
      id: alarm.id,
      deviceName: alarm.device_name || alarm.channel_id.toString() || '-',
      alarmLevel: alarmLevelText[alarm.warning_level] || 'Alarm',
      alarmMsg: fallbackMessage,
    }
  }

  return {
    id: alarm.alarm_id,
    deviceName: alarm.device_name || alarm.device || alarm.channel_id?.toString() || '-',
    alarmLevel: alarmLevelText[alarm.level] || 'Alarm',
    alarmMsg: alarm.message.trim() || 'Alarm',
  }
}

const fetchHomeAlarms = async () => {
  const requestVersion = alarmListVersion
  const requestToken = ++alarmRequestVersion
  if (sampleMode.value) {
    alarmInfoList.value = buildDemoAlarms(sampleFixture.snapshot)
    alarmLoadState.value = 'ready'
    refreshingAlarms.value = false
    alarmPullDistance.value = 0
    return
  }
  refreshingAlarms.value = true
  try {
    const response = await getCurrentAlarms({ page: 1, page_size: 8 })
    if (requestToken !== alarmRequestVersion) return
    if (response.success && requestVersion === alarmListVersion) {
      alarmInfoList.value = (response.data?.list ?? []).map(toHomeAlarm)
      alarmLoadState.value = 'ready'
    } else if (requestVersion === alarmListVersion) {
      alarmInfoList.value = []
      alarmLoadState.value = 'error'
    }
  } catch (error) {
    if (requestToken === alarmRequestVersion && requestVersion === alarmListVersion) {
      alarmInfoList.value = []
      alarmLoadState.value = 'error'
    }
    console.error('Failed to fetch current alarms:', error)
  } finally {
    if (requestToken === alarmRequestVersion) {
      refreshingAlarms.value = false
      alarmPullDistance.value = 0
    }
  }
}

function handleHomeAlarm(alarm: AlarmMessage['data']) {
  if (sampleMode.value) return
  alarmListVersion += 1
  alarmLoadState.value = 'ready'
  const id = alarm.alarm_id
  if (alarm.status === 0) {
    alarmInfoList.value = alarmInfoList.value.filter((item) => String(item.id) !== String(id))
    return
  }
  alarmInfoList.value = [
    toHomeAlarm(alarm),
    ...alarmInfoList.value.filter((item) => String(item.id) !== String(id)),
  ].slice(0, 8)
}

const handleAlarmTouchStart = (event: TouchEvent) => {
  if (refreshingAlarms.value) return
  alarmTouchStartY.value = event.touches[0]?.clientY ?? null
}

const handleAlarmTouchMove = (event: TouchEvent) => {
  if (alarmTouchStartY.value === null || refreshingAlarms.value) return
  const distance = (event.touches[0]?.clientY ?? 0) - alarmTouchStartY.value
  if (distance > 0) alarmPullDistance.value = Math.min(distance * 0.5, 80)
}

const handleAlarmTouchEnd = () => {
  if (alarmPullDistance.value >= ALARM_PULL_TRIGGER) {
    fetchHomeAlarms()
  } else {
    alarmPullDistance.value = 0
  }
  alarmTouchStartY.value = null
}

watch(wsManager.status, (status) => {
  if (sampleMode.value) return
  if (status === 'connected') fetchHomeAlarms()
  else {
    alarmListVersion += 1
    alarmRequestVersion += 1
    refreshingAlarms.value = false
    alarmInfoList.value = []
    alarmLoadState.value = 'error'
  }
})

// ─── 图表数据（Power Curve + Energy Chart）────────────────────
const chartXAxisData = ref<string[]>([])
const historyState = ref<'loading' | 'ready' | 'empty' | 'error'>('loading')
const historyNotice = computed(() =>
  historyState.value === 'error'
    ? 'Historical data unavailable'
    : historyState.value === 'loading'
      ? 'Loading history...'
      : 'No history data',
)

const chartColors = { pv: '#6786b3', diesel: '#0035a2', ess: '#005ee8' }
type HomeChartSeries = { name: string; data: (number | null)[]; color: string }
const lineChartSeries = ref<HomeChartSeries[]>([])
const energySeries = ref<HomeChartSeries[]>([])

const xAxiosOption = computed(() => ({ xAxiosData: chartXAxisData.value }))
const yAxiosOption = { yUnit: 'kWh' }
const lineChartYAxiosOption = { yUnit: 'kW' }

const fmtLabel = (ts: string) => dayjs(ts).format('HH:mm')
const statistics = useEnergyStatistics(() => true, { realtime: false })
let chartRequestToken = 0
let chartAbortController: AbortController | undefined
let activeChartKey: string | undefined

const fetchHomeChartData = async () => {
  if (sampleMode.value) {
    chartRequestToken += 1
    chartAbortController?.abort()
    chartXAxisData.value = sampleFixture.xAxisData
    lineChartSeries.value = sampleFixture.lineChartSeries
    energySeries.value = sampleFixture.energyChartSeries
    historyState.value = 'ready'
    return
  }
  if (statistics.loading.value) {
    chartRequestToken += 1
    chartAbortController?.abort()
    activeChartKey = undefined
    historyState.value = 'loading'
    return
  }
  const metrics = statistics.metrics.value
  const series = statisticRequests(metrics)
  const key = JSON.stringify(metrics)
  if (activeChartKey === key) return
  const myToken = ++chartRequestToken
  chartAbortController?.abort()
  chartAbortController = new AbortController()
  const controller = chartAbortController
  activeChartKey = undefined
  chartXAxisData.value = []
  lineChartSeries.value = []
  energySeries.value = []
  if (!series.length) {
    historyState.value = 'empty'
    return
  }
  historyState.value = 'loading'
  activeChartKey = key
  const recent = getRecentHoursRange(6)
  const range = { start_time: recent.start!, end_time: recent.end! }
  try {
    const res = await batchQueryHistory(buildBatchQueryRequest(range, series), controller.signal)
    if (myToken !== chartRequestToken) return
    if (!res.success) {
      historyState.value = 'error'
      return
    }
    const queryMeta = historyQueryMetaFromResponse(range, res.data)
    const chart = buildStatisticChartData(metrics, res.data?.series ?? [], queryMeta)
    chartXAxisData.value = chart.timestamps.map(fmtLabel)
    historyState.value = chart.timestamps.length ? 'ready' : 'empty'
    lineChartSeries.value = [
      { name: 'PV', data: chart.values('pvPower'), color: chartColors.pv },
      { name: 'DG', data: chart.values('dgPower'), color: '#9bbce7' },
      { name: 'ESS', data: chart.values('essPower'), color: chartColors.ess },
    ]
    energySeries.value = [
      { name: 'PV', data: chart.values('pvEnergy'), color: chartColors.pv },
      { name: 'DG', data: chart.values('dgEnergy'), color: chartColors.diesel },
      { name: 'ESS Discharge', data: chart.values('essEnergy'), color: chartColors.ess },
    ]
  } catch (error) {
    if (myToken !== chartRequestToken || controller.signal.aborted) return
    historyState.value = 'error'
    console.error('Failed to fetch home chart data:', error)
  } finally {
    if (myToken === chartRequestToken) {
      activeChartKey = undefined
      if (historyState.value === 'loading') historyState.value = 'error'
    }
  }
}

watch([statistics.loading, statistics.metrics, sampleMode], fetchHomeChartData, { immediate: true })
watch(
  sampleMode,
  (sample) => {
    if (sample) {
      applyHomepageBatch({ updates: snapshotToPointUpdates(sampleFixture.snapshot) }, true)
      void fetchHomeAlarms()
    } else {
      Object.keys(pointStore).forEach((id) => delete pointStore[Number(id)])
      void fetchHomeAlarms()
    }
  },
  { immediate: true },
)
let historyTimer: ReturnType<typeof setInterval> | undefined
onMounted(() => {
  historyTimer = setInterval(fetchHomeChartData, 60_000)
})

onUnmounted(() => {
  // 标记旧请求失效，防止卸载后回调写入已销毁组件
  chartRequestToken += 1
  chartAbortController?.abort()
  alarmListVersion += 1
  alarmRequestVersion += 1
  if (historyTimer) clearInterval(historyTimer)
})
</script>

<style scoped lang="scss">
.home-chart-empty {
  display: flex;
  align-items: center;
  justify-content: center;
  height: 100%;
  color: var(--vt-text-secondary);
  font-size: 0.14rem;
}

.home {
  position: relative;
  width: 100%;
  height: 100%;
  display: flex;
  justify-content: space-between;
  z-index: 2;

  .home-left {
    position: relative;
    z-index: 2;
    flex: 1 1 0;
    height: 100%;
    min-width: 0;
    min-height: 0;
    margin-right: 0.2rem;
    display: flex;
    flex-direction: column;
    justify-content: space-between;

    .home-left-top {
      width: 100%;
      height: 0.8rem;
      padding-top: 0.2rem;
      display: grid;
      grid-template-columns: repeat(3, 27%) minmax(0, 1fr);
      z-index: 1;

      .home-left-top-item {
        height: 0.7rem;
      }
    }

    .home-left-middle {
      width: 100%;
      height: calc(69% - 1.2rem);
      flex: 1;
      min-height: 0;
      // background-image: url('@/assets/images/tuopu.png');
      // background-size: 100% 100%;
      // background-repeat: no-repeat;
      // background-position: center;

      img {
        width: 100%;
        height: 100%;
        object-fit: contain;
      }
    }

    .home-left-bottom {
      width: 100%;
      height: 30.89%;
      display: flex;
      justify-content: space-between;

      .home-left-EnergyChart {
        width: calc((100% - 0.2rem) / 2);
        height: 100%;
      }

      .home-left-LineChart {
        width: calc((100% - 0.2rem) / 2);
        height: 100%;
      }
    }
  }

  .home-right {
    position: relative;
    z-index: 2;

    width: 3.6rem;
    flex: none;
    height: 100%;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: 0.2rem;

    .home-station {
      width: 100%;
      height: 36.75%;
      min-height: 0;
      overflow: hidden;

      .home-stationList {
        height: 100%;
        min-height: 0;
        padding-top: 0.08rem;
        display: flex;
        flex-direction: column;
        overflow: hidden;

        .home-stationItem {
          height: auto;
          min-height: 0;
          flex: 1 1 0;
          overflow: hidden;
          padding-top: 0.12rem;
          padding-bottom: 0.13rem;
          border-bottom: 0.01rem dashed var(--vt-border-color-dashed);

          &:last-child {
            border-bottom: none;
            // padding-bottom: 0;
            margin-bottom: 0;
          }
        }
      }
    }

    .home-device {
      width: 100%;
      height: 28.27%;
      min-height: 0;
      overflow: hidden;
    }

    .home-alarms {
      height: 30.89%;
      width: 100%;
      min-height: 0;
      overflow: hidden;

      .home-alarmsList {
        height: 100%;
        overflow-y: auto;
        touch-action: pan-y;
        // 使用细滚动条，避免 Safari 将悬停时的滚动条绘制成粗竖块
        scrollbar-width: thin;
        scrollbar-color: rgba(255, 255, 255, 0.28) transparent;
        -ms-overflow-style: none;
        /* IE and Edge */

        // WebKit 浏览器使用 2px 滑块，轨道保持透明
        &::-webkit-scrollbar {
          width: 0.02rem;
          height: 0.02rem;
        }

        &::-webkit-scrollbar-track {
          background: transparent;
        }

        &::-webkit-scrollbar-thumb {
          background: rgba(255, 255, 255, 0.28);
          border-radius: 999px;
        }

        .home-alarmsRefreshHint,
        .home-alarmsEmpty {
          padding: 0.12rem 0;
          color: rgba(255, 255, 255, 0.55);
          font-size: 0.13rem;
          text-align: center;
        }

        // 悬停时保持细滚动条，不让 Safari 恢复系统默认粗度
        &:hover {
          &::-webkit-scrollbar {
            width: 0.02rem;
            height: 0.02rem;
          }

          &::-webkit-scrollbar-thumb {
            border-radius: 999px;
          }
        }

        .home-alarmsItem {
          min-height: 0.6rem;
          border-bottom: 0.01rem dashed var(--vt-border-color-dashed);
          display: grid;
          /* 设备名 0.9rem，可容纳 Diesel Generator / PV Group 等两行完整名称。 */
          grid-template-columns: 0.9rem 0.46rem minmax(0, 1fr);
          column-gap: 0.1rem;
          align-items: center;

          .alarms__item-name {
            min-width: 0;
            font-size: 0.16rem;
            font-weight: 700;
            line-height: 0.2rem;
            overflow: hidden;
            word-break: break-word;
            display: -webkit-box;
            -webkit-box-orient: vertical;
            -webkit-line-clamp: 2;
          }

          .alarms__item-icon {
            width: 0.46rem;
            height: 0.2rem;
            object-fit: contain;
          }

          .alarms__item-msg {
            min-width: 0;
            font-size: 0.14rem;
            line-height: 0.16rem;
            font-weight: 400;
            overflow: hidden;
            word-break: break-word;
            display: -webkit-box;
            -webkit-box-orient: vertical;
            -webkit-line-clamp: 2;
          }
        }
      }
    }
  }
}
</style>
