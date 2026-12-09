<template>
  <section class="statistics-page" aria-label="Overview" :aria-busy="loading || alarmLoading">
    <ReportPeriodToolbar
      v-model:period="period"
      v-model:day="day"
      v-model:month="month"
      v-model:custom="custom"
    >
      <el-button :icon="Refresh" :loading="loading || alarmLoading" @click="refreshAll"
        >Refresh</el-button
      >
    </ReportPeriodToolbar>
    <div class="statistics-page__body">
      <div
        v-if="metadataError || historyError || pointError"
        class="statistics-page__feedback"
        role="alert"
      >
        {{
          metadataError
            ? 'Devices unavailable'
            : historyError
              ? 'History unavailable'
              : 'Some device points are unavailable'
        }}
        <el-button text @click="refresh">Retry</el-button>
      </div>
      <div v-if="limited" class="statistics-page__feedback" role="status">
        Record limit reached. Select a shorter period.
      </div>
      <template v-if="data && range">
        <div class="statistics-page__summary vt-glass-panel">
          <article
            v-for="(metric, index) in STATISTICS_METRICS"
            :key="metric.key"
            class="statistics-page__metric"
            :style="{ '--metric-color': metric.color }"
          >
            <header>
              <el-icon><component :is="icons[index]" /></el-icon>{{ metric.label }}
            </header>
            <div class="statistics-page__value">
              {{ loading ? '—' : statisticsNumber(data.totals[metric.key].value)
              }}<small>kWh</small>
            </div>
            <p
              v-if="
                !loading &&
                data.totals[metric.key].value === null &&
                data.totals[metric.key].recorded !== null
              "
              class="statistics-page__badge is-partial"
            >
              Recorded {{ statisticsNumber(data.totals[metric.key].recorded) }} kWh
            </p>
            <p
              v-else-if="!loading && mixedBoundary(metric.key)"
              title="These devices meter different boundaries (e.g. PV AC and DC) and cannot be summed."
            >
              Total unavailable
            </p>
            <p
              v-else-if="!loading && changes[metric.key] !== null"
              class="statistics-page__change"
              :title="`Previous: ${statisticsNumber(previousData?.totals[metric.key].value)} kWh`"
            >
              <span :class="changes[metric.key]! >= 0 ? 'is-up' : 'is-down'"
                >{{ changes[metric.key]! >= 0 ? '▲' : '▼' }}
                {{ statisticsNumber(Math.abs(changes[metric.key]!)) }}%</span
              >
              vs {{ previousPeriodLabel(period) }}
            </p>
          </article>
        </div>
        <div class="statistics-page__row">
          <section class="statistics-page__panel vt-glass-panel">
            <header class="statistics-page__panel-header">
              <h2>Energy flow</h2>
              <div
                class="statistics-page__segments statistics-page__segments--title"
                role="group"
                aria-label="Energy flow view"
              >
                <button
                  v-for="item in flowViews"
                  :key="item.id"
                  :class="{ 'is-active': activeFlowView === item.id }"
                  :aria-pressed="activeFlowView === item.id"
                  :title="item.hint"
                  @click="flowView = item.id"
                >
                  {{ item.label }}
                </button>
              </div>
            </header>
            <template v-if="activeFlowView === 'energy'">
              <div v-if="hasChartValues && !loading" class="statistics-page__chart">
                <StatisticsChart
                  :labels="chartLabels"
                  :tooltip-labels="energyTooltipLabels"
                  :series="chartSeries"
                  unit="kWh"
                  description="Period energy supply and use in kilowatt hours"
                />
              </div>
              <div v-else class="statistics-page__chart statistics-page__chart-empty">
                {{ loading ? 'Loading…' : 'No energy data' }}
              </div>
            </template>
            <template v-else>
              <div v-if="hasPowerValues && !loading" class="statistics-page__chart">
                <StatisticsChart
                  :labels="operationLabels"
                  :tooltip-labels="operationTimes"
                  :series="powerSeries"
                  unit="kW"
                  :area-opacity="0"
                  description="Site power comparison"
                />
              </div>
              <div v-else class="statistics-page__chart statistics-page__chart-empty">
                {{ loading ? 'Loading…' : 'No power history' }}
              </div>
            </template>
          </section>
          <section class="statistics-page__panel vt-glass-panel">
            <header class="statistics-page__panel-header">
              <h2
                title="The PV share is the solar self-sufficiency: off-grid, storage only shifts PV or diesel energy."
              >
                Generation mix
              </h2>
            </header>
            <StatisticsDonut
              v-if="generationMix"
              :items="generationMix"
              unit="kWh"
              description="PV and diesel generation share"
            >
              <template v-if="indicators?.selfSufficiency != null" #center>
                <span class="statistics-page__mix-center">
                  <strong
                    >{{ statisticsNumber(indicators.selfSufficiency) }}<small>%</small></strong
                  >
                  Self-sufficiency
                </span>
              </template>
            </StatisticsDonut>
            <div v-else class="statistics-page__small-empty">
              {{
                loading
                  ? 'Loading…'
                  : indicators?.selfSufficiency != null
                    ? `Self-sufficiency: ${statisticsNumber(indicators.selfSufficiency)}%`
                    : 'No generation totals'
              }}
            </div>
          </section>
        </div>
        <div class="statistics-page__row">
          <section class="statistics-page__panel vt-glass-panel">
            <header class="statistics-page__panel-header">
              <h2>Storage operation</h2>
            </header>
            <el-select
              v-if="socPoints.length > 1"
              :model-value="socPoint?.id"
              @update:model-value="socId = $event"
              aria-label="Storage system"
              class="statistics-page__battery-select"
            >
              <el-option
                v-for="point in socPoints"
                :key="point.id"
                :label="point.device"
                :value="point.id"
              />
            </el-select>
            <StatisticsComboChart
              v-if="data.grouped && hasDailyStorage && !loading"
              :labels="chartLabels"
              :tooltip-labels="energyTooltipLabels"
              :lines="dailyStorageSeries.lines"
              :bars="dailyStorageSeries.bars"
              unit="kWh"
              description="Daily storage energy and SOC range"
            />
            <StatisticsComboChart
              v-else-if="!data.grouped && hasStorageValues && !loading"
              :labels="operationLabels"
              :tooltip-labels="operationTimes"
              :lines="storageSeries.lines"
              :bars="storageSeries.bars"
            />
            <div v-else class="statistics-page__small-empty">
              {{ loading ? 'Loading…' : 'No storage history' }}
            </div>
          </section>
          <section class="statistics-page__panel vt-glass-panel" aria-label="Battery">
            <header class="statistics-page__panel-header">
              <h2>Battery</h2>
              <span v-if="socPoint && socPoints.length > 1" class="statistics-page__range">{{
                socPoint.device
              }}</span>
            </header>
            <div class="statistics-page__indicators">
              <div
                v-if="socProfile?.recorded && !loading"
                class="statistics-page__soc-bands"
                title="Recorded hours by SOC band"
              >
                <span class="statistics-page__soc-caption">Time in SOC range:</span>
                <div class="statistics-page__soc-track" aria-hidden="true">
                  <template v-for="(band, index) in SOC_BANDS" :key="band.label">
                    <span
                      v-if="socProfile.bands[index]"
                      :style="{ flexGrow: socProfile.bands[index], background: band.color }"
                    ></span>
                  </template>
                </div>
                <ul>
                  <li
                    v-for="(band, index) in SOC_BANDS"
                    :key="band.label"
                    :style="{ '--band-color': band.color }"
                  >
                    <span
                      >{{ band.label }} <small>{{ band.range }}</small></span
                    >
                    <strong>{{ socProfile.bands[index] }}<small>h</small></strong>
                    <small
                      >{{
                        statisticsNumber((socProfile.bands[index]! / socProfile.recorded) * 100)
                      }}%</small
                    >
                  </li>
                </ul>
              </div>
              <div v-else class="statistics-page__soc-bands statistics-page__chart-empty">
                {{ loading ? 'Loading…' : 'No SOC history' }}
              </div>
              <IndicatorTiles :items="batteryItems" :loading="loading" />
            </div>
          </section>
        </div>
        <div v-if="diesel" class="statistics-page__row">
          <section class="statistics-page__panel vt-glass-panel">
            <header class="statistics-page__panel-header">
              <h2
                title="Hourly average output ÷ rated Max Power, counted over running hours. Long low-load running wastes fuel and causes carbon build-up."
              >
                Diesel generator load rate
              </h2>
            </header>
            <div v-if="diesel.bands && diesel.runtime && !loading" class="statistics-page__chart">
              <StatisticsChart
                :labels="[...LOAD_RATE_BANDS]"
                :series="dieselSeries"
                unit="h"
                :show-legend="false"
                description="Generator running hours by load rate"
              />
            </div>
            <div v-else class="statistics-page__chart statistics-page__chart-empty">
              {{
                loading
                  ? 'Loading…'
                  : !diesel.bands
                    ? 'Set the generator Max Power property to see load rates'
                    : 'Generator did not run in this period'
              }}
            </div>
          </section>
          <section class="statistics-page__panel vt-glass-panel" aria-label="Diesel generator">
            <header class="statistics-page__panel-header"><h2>Diesel generator</h2></header>
            <div class="statistics-page__indicators">
              <IndicatorTiles :items="dieselItems" :loading="loading" />
            </div>
          </section>
        </div>
        <div class="statistics-page__row">
          <section class="statistics-page__panel vt-glass-panel">
            <header class="statistics-page__panel-header">
              <h2 title="Ranked by new alarm count; ties use critical count">Device alarm Top 5</h2>
            </header>
            <div v-if="alarmLoading" class="statistics-page__small-empty">Loading…</div>
            <div
              v-else-if="alarmError || alarmIncomplete"
              class="statistics-page__small-empty"
              role="alert"
            >
              Alarm data unavailable
            </div>
            <template v-else-if="alarms">
              <div
                v-if="alarms.deviceTop5.length"
                class="statistics-page__table-wrap statistics-page__device-ranking"
              >
                <el-table :data="alarms.deviceTop5" row-key="id" table-layout="fixed">
                  <el-table-column label="Rank" min-width="60">
                    <template #default="{ $index }">{{ $index + 1 }}</template>
                  </el-table-column>
                  <el-table-column label="Device" min-width="170">
                    <template #default="{ row: device }">
                      <router-link class="statistics-page__device-link" :to="deviceAlarmsLink(device)">
                        {{ device.name }}
                      </router-link>
                    </template>
                  </el-table-column>
                  <el-table-column prop="total" label="Alarms" min-width="50" />
                  <el-table-column label="Share" min-width="170">
                    <template #default="{ row: device }">
                      <el-progress
                        :percentage="Number(((device.total / alarms.total) * 100).toFixed(2))"
                        :stroke-width="6"
                        :format="formatAlarmShare"
                        color="#64c8ff"
                      />
                    </template>
                  </el-table-column>
                  <el-table-column prop="critical" label="Critical" min-width="70" />
                </el-table>
              </div>
              <div v-else class="statistics-page__small-empty">
                {{ alarms.total ? 'No device-linked alarms' : 'No alarms in this period' }}
              </div>
              <p v-if="alarms.unassigned" class="statistics-page__ranking-note">
                {{ alarms.unassigned }} alarms without a linked device
              </p>
            </template>
            <div v-else class="statistics-page__small-empty">No alarm data</div>
          </section>
          <section class="statistics-page__panel vt-glass-panel">
            <header class="statistics-page__panel-header"><h2>Alarm overview</h2></header>
            <div v-if="alarmLoading" class="statistics-page__small-empty">Loading…</div>
            <div
              v-else-if="alarmError || alarmIncomplete"
              class="statistics-page__small-empty"
              role="alert"
            >
              {{
                alarmIncomplete
                  ? 'Select a shorter period to load all alarms.'
                  : 'Alarm data unavailable'
              }}<el-button text @click="refreshAlarms">Retry</el-button>
            </div>
            <template v-else-if="alarms">
              <StatisticsDonut
                v-if="alarms.total"
                :items="alarms.levels"
                unit="alarms"
                description="New alarms by severity"
              >
                <template #center>
                  <span class="statistics-page__mix-center">
                    <strong>{{ alarms.total }}</strong>
                    New alarms
                  </span>
                </template>
              </StatisticsDonut>
              <div v-else class="statistics-page__small-empty">No alarms in this period</div>
            </template>
            <div v-else class="statistics-page__small-empty">No alarm data</div>
          </section>
        </div>
      </template>
      <div v-else class="statistics-page__empty vt-glass-panel">
        <h2>Select a period</h2>
        <p>Select a valid range (up to 93 days).</p>
      </div>
    </div>
  </section>
</template>
<script setup lang="ts">
import { computed, ref } from 'vue'
import { Refresh, Sunny, Lightning, OfficeBuilding, Bottom, Top } from '@element-plus/icons-vue'
import ReportPeriodToolbar from './ReportPeriodToolbar.vue'
import StatisticsChart from './StatisticsChart.vue'
import StatisticsDonut from './StatisticsDonut.vue'
import StatisticsComboChart from './StatisticsComboChart.vue'
import IndicatorTiles, { type IndicatorItem } from './IndicatorTiles.vue'
import { overviewPowerSeries, storageOperationSeries } from '@/utils/statisticsOperations'
import { useStatisticsAlarms } from '@/composables/useStatisticsAlarms'
import { useProductionStatistics } from '@/composables/useProductionStatistics'
import { energyProfileMetrics } from '@/utils/statisticsEnergyProfile'
import {
  ENERGY_KEYS,
  HOUR,
  STATISTICS_METRICS,
  sourcesCombinable,
  statisticsNumber,
  statisticsTime,
  statisticsTooltipTime,
  type EnergyKey,
} from '@/utils/productionStatistics'
import {
  buildDieselOperation,
  buildSocProfile,
  buildStatisticsIndicators,
  dailySocRange,
  dailySourceEnergy,
  LOAD_RATE_BANDS,
  previousPeriodLabel,
  SOC_BANDS,
  statisticsChange,
} from '@/utils/statisticsIndicators'
const {
  sampleMode,
  period,
  day,
  month,
  custom,
  range,
  sources,
  points,
  series,
  data,
  loading,
  metadataError,
  historyError,
  pointError,
  limited,
  previousData,
  ratings,
  refresh,
} = useProductionStatistics(undefined, { storage: true, power: true, compare: true })
const {
  result: alarms,
  loading: alarmLoading,
  error: alarmError,
  incomplete: alarmIncomplete,
  refresh: refreshAlarms,
} = useStatisticsAlarms(range, sampleMode)
function refreshAll() {
  refresh()
  void refreshAlarms()
}
const formatAlarmShare = (value: number) => `${statisticsNumber(value)}%`
function deviceAlarmsLink(device: { id: number; name: string }) {
  return {
    path: '/alarm/alarmHistoryRecords',
    query: {
      instanceId: String(device.id),
      deviceName: device.name,
      start_time: String(Math.floor(range.value!.start / 1000)),
      end_time: String(Math.ceil(range.value!.end / 1000) - 1),
      ...(sampleMode.value ? { data: 'sample' } : {}),
    },
  }
}
const FLOW_VIEWS = [
  { id: 'energy', label: 'Energy', hint: 'Energy supply and use (kWh)' },
  { id: 'power', label: 'Power', hint: 'Last power reading of each hour (kW)' },
] as const
type FlowView = (typeof FLOW_VIEWS)[number]['id']
const flowView = ref<FlowView>('energy')
const flowViews = computed(() => FLOW_VIEWS)
const activeFlowView = computed<FlowView>(() =>
  flowViews.value.some((item) => item.id === flowView.value) ? flowView.value : 'energy',
)
const socId = ref('')
const socPoints = computed(() =>
  points.value.filter((point) => /\bSOC\b/i.test(point.name) && point.unit === '%'),
)
const socPoint = computed(
  () => socPoints.value.find((point) => point.id === socId.value) ?? socPoints.value[0],
)
const operationLabels = computed(
  () =>
    data.value?.hours.map(
      (ts) =>
        (period.value === 'day' ? '' : statisticsTooltipTime(ts).slice(5, 10) + ' ') +
        statisticsTime(ts),
    ) ?? [],
)
const operationTimes = computed(
  () => data.value?.hours.map((ts) => statisticsTooltipTime(ts)) ?? [],
)
const powerSeries = computed(() =>
  overviewPowerSeries(sources.value, points.value, series.value, data.value?.hours ?? []),
)
const storageSeries = computed(() =>
  storageOperationSeries(socPoint.value, points.value, series.value, data.value?.hours ?? []),
)
const hasPowerValues = computed(() =>
  powerSeries.value.some((item) => item.data.some((value) => value !== null)),
)
const hasStorageValues = computed(() =>
  [...storageSeries.value.lines, ...storageSeries.value.bars].some((item) =>
    item.data.some((value) => value !== null),
  ),
)
function mixedBoundary(key: EnergyKey) {
  const matching = sources.value.filter((source) => source.key === key)
  return matching.length > 1 && !sourcesCombinable(matching)
}
const changes = computed(
  () =>
    Object.fromEntries(
      ENERGY_KEYS.map((key) => [
        key,
        statisticsChange(
          data.value?.totals[key].value ?? null,
          previousData.value?.totals[key].value,
        ),
      ]),
    ) as Record<EnergyKey, number | null>,
)
const indicators = computed(() =>
  data.value ? buildStatisticsIndicators(data.value, ratings.value) : null,
)
const shortTime = (ts: number) => statisticsTooltipTime(ts).slice(period.value === 'day' ? 11 : 5)
const dates = computed(() => data.value?.rows.map((row) => row.date) ?? [])
const socProfile = computed(() =>
  socPoint.value && data.value && range.value
    ? buildSocProfile(
        socPoint.value,
        series.value,
        data.value.hours,
        range.value.start,
        Math.min(range.value.end, (data.value.hours[data.value.hours.length - 1] ?? 0) + HOUR),
      )
    : null,
)
/** Multi-day storage view: the selected battery's daily energy with its SOC range. */
const dailyStorageSeries = computed(() => {
  const soc = socPoint.value
  if (!soc || !data.value || !range.value) return { bars: [], lines: [] }
  const battery = (key: EnergyKey) =>
    sources.value.find((source) => source.key === key && source.instanceId === soc.instanceId)?.id
  const socRange = dailySocRange(soc, series.value, dates.value, range.value.start, range.value.end)
  return {
    bars: [
      {
        name: 'Charge',
        data: dailySourceEnergy(data.value, battery('charge'), dates.value),
        color: '#a78bfa',
      },
      {
        name: 'Discharge',
        data: dailySourceEnergy(data.value, battery('discharge'), dates.value),
        color: '#ff8733',
      },
    ],
    lines: [
      { name: 'SOC max', data: socRange.max, color: '#8bdc81' },
      { name: 'SOC min', data: socRange.min, color: '#69cbff' },
    ],
  }
})
const hasDailyStorage = computed(() =>
  [...dailyStorageSeries.value.bars, ...dailyStorageSeries.value.lines].some((item) =>
    item.data.some((value) => value !== null),
  ),
)
const ratingNote = (missing: boolean, property: string) => (missing ? `${property} not set` : '')
const batteryItems = computed<IndicatorItem[]>(() => {
  const profile = socProfile.value
  const capacityMissing = sources.value.some(
    (source) => source.key === 'discharge' && !ratings.value[source.instanceId]?.capacity,
  )
  return [
    {
      label: 'Average SOC:',
      value: statisticsNumber(profile?.average),
      unit: '%',
      progress: profile?.average,
      hint: 'Time-weighted average of all samples',
    },
    {
      label: 'Lowest SOC:',
      value: statisticsNumber(profile?.minimum),
      unit: '%',
      progress: profile?.minimum,
      note: profile?.minimumTime != null ? shortTime(profile.minimumTime) : '',
      tone: profile?.minimum != null && profile.minimum < 20 ? 'warning' : undefined,
    },
    {
      label: 'Highest SOC:',
      value: statisticsNumber(profile?.maximum),
      unit: '%',
      progress: profile?.maximum,
      note: profile?.maximumTime != null ? shortTime(profile.maximumTime) : '',
    },
    {
      label: 'Battery cycles:',
      value: statisticsNumber(indicators.value?.equivalentCycles),
      note: ratingNote(capacityMissing, 'Max Capacity') || 'Discharge ÷ capacity',
      hint: 'Site storage discharge ÷ total rated capacity (device property Max Capacity)',
    },
  ]
})
const diesel = computed(() => (data.value ? buildDieselOperation(data.value, ratings.value) : null))
const dieselSeries = computed(() => [
  {
    name: 'Running hours',
    data: diesel.value?.bands ?? [],
    color: '#f6c85f',
    type: 'bar' as const,
  },
])
const dieselItems = computed<IndicatorItem[]>(() => {
  const value = diesel.value
  const generators = sources.value.filter((source) => source.key === 'diesel')
  const missing = (key: 'maxPower' | 'fuelRate') =>
    generators.some((source) => !ratings.value[source.instanceId]?.[key])
  const possible = (data.value?.hours.length ?? 0) * generators.length
  const runtimeShare = value && possible ? (value.runtime / possible) * 100 : null
  return [
    {
      label: 'Runtime:',
      value: statisticsNumber(value?.runtime, 0),
      unit: 'h',
      progress: runtimeShare,
      note: runtimeShare != null ? `${statisticsNumber(runtimeShare)}% of the period` : '',
      hint: 'Recorded hours in which a generator energy counter increased',
    },
    {
      label: 'Average load rate:',
      value: statisticsNumber(value?.averageRate),
      unit: '%',
      progress: value?.averageRate,
      note: ratingNote(missing('maxPower'), 'Max Power'),
      tone: value?.averageRate != null && value.averageRate < 30 ? 'warning' : undefined,
      hint: 'Hourly average output ÷ rated Max Power, over running hours',
    },
    {
      label: 'Low-load running:',
      value: statisticsNumber(value?.lowLoadShare),
      unit: '%',
      progress: value?.lowLoadShare,
      note: 'Below 30% load rate',
      tone: value?.lowLoadShare != null && value.lowLoadShare > 30 ? 'warning' : undefined,
      hint: 'Share of running hours below 30% load rate',
    },
    {
      label: 'Estimated fuel:',
      value: statisticsNumber(value?.fuel),
      unit: 'L',
      note:
        ratingNote(missing('fuelRate'), 'Fuel Consumption Rate') || 'Generation × consumption rate',
      hint: 'Diesel generation × device property Fuel Consumption Rate',
    },
  ]
})
const generationMix = computed(() => {
  if (
    loading.value ||
    !data.value ||
    sources.value.some((source) => source.key === 'pv' && source.boundary !== 'PV AC output')
  )
    return null
  const keys = ['pv', 'diesel'] as const
  const present = keys.filter((key) => sources.value.some((source) => source.key === key))
  if (!present.length || present.some((key) => data.value!.totals[key].value === null)) return null
  const mix = present.map((key) => ({
    name: key === 'pv' ? 'PV' : 'DG',
    value: data.value!.totals[key].value!,
    color: key === 'pv' ? '#69cbff' : '#f6c85f',
  }))
  return mix.some((item) => item.value > 0) ? mix : null
})
const icons = [Sunny, Lightning, OfficeBuilding, Bottom, Top]
const chartLabels = computed(
  () =>
    data.value?.rows.map((row) =>
      data.value!.grouped
        ? row.date.slice(5)
        : (row.label.split(', ')[1]?.split(' ')[0] ?? row.label),
    ) ?? [],
)
const energyTooltipLabels = computed(() => {
  const current = data.value
  return (
    current?.rows.map((row) =>
      current.grouped ? row.date : statisticsTooltipTime(Number(row.key)),
    ) ?? []
  )
})
const chartSeries = computed(() =>
  energyProfileMetrics(sources.value).map((metric) => ({
    name: metric.name,
    data: data.value?.rows.map((row) => row.cells[metric.key].value) ?? [],
    color: metric.color,
    stack: metric.stack,
    type: 'bar' as const,
  })),
)
const hasChartValues = computed(() =>
  chartSeries.value.some((series) => series.data.some((value) => value !== null)),
)
</script>
<style scoped lang="scss">
@use '@/assets/styles/components/statistics-page';
</style>
