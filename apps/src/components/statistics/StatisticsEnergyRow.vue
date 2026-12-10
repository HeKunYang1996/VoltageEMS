<template>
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
            @click="emit('update:flowView', item.id)"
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
        <template v-if="selfSufficiency != null" #center>
          <span class="statistics-page__mix-center">
            <strong>{{ statisticsNumber(selfSufficiency) }}<small>%</small></strong>
            Self-sufficiency
          </span>
        </template>
      </StatisticsDonut>
      <div v-else class="statistics-page__small-empty">
        {{
          loading
            ? 'Loading…'
            : selfSufficiency != null
              ? `Self-sufficiency: ${statisticsNumber(selfSufficiency)}%`
              : 'No generation totals'
        }}
      </div>
    </section>
  </div>
</template>
<script setup lang="ts">
import StatisticsChart, { type StatisticsChartSeries } from './StatisticsChart.vue'
import StatisticsDonut from './StatisticsDonut.vue'
import { statisticsNumber } from '@/utils/productionStatistics'

export interface FlowViewOption {
  id: 'energy' | 'power'
  label: string
  hint: string
}

defineProps<{
  flowViews: readonly FlowViewOption[]
  activeFlowView: 'energy' | 'power'
  hasChartValues: boolean
  chartLabels: string[]
  energyTooltipLabels: string[]
  chartSeries: StatisticsChartSeries[]
  hasPowerValues: boolean
  operationLabels: string[]
  operationTimes: string[]
  powerSeries: StatisticsChartSeries[]
  generationMix: { name: string; value: number; color: string }[] | null
  selfSufficiency: number | null | undefined
  loading: boolean
}>()

const emit = defineEmits<{ 'update:flowView': [value: 'energy' | 'power'] }>()
</script>
