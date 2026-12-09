<template>
  <section class="hybrid-operation">
    <div class="hybrid-operation__heading">
      <h2>Power overview</h2>
      <span>kW</span>
    </div>
    <div class="hybrid-operation__rail">
      <section
        v-for="side in sides"
        :key="side.title"
        class="hybrid-operation__port"
        :class="{ 'is-output': side.title === 'AC output' }"
      >
        <div class="hybrid-operation__port-title">
          <el-icon><component :is="side.icon" /></el-icon>
          <h3>{{ side.title }}</h3>
        </div>
        <div class="hybrid-operation__power">
          <strong>{{ side.primary?.value ?? '—' }}</strong
          ><span v-if="side.primary?.unit">{{ side.primary.unit }}</span>
        </div>
        <span
          v-if="side.primary && side.primary.quality !== 'fresh'"
          class="hybrid-operation__quality"
          >{{ qualityLabel(side.primary.quality) }}</span
        >
        <dl>
          <div v-for="item in side.readings" :key="item.name">
            <dt>{{ item.label }}</dt>
            <dd>
              {{ item.metric?.value ?? '—'
              }}<small v-if="item.metric?.unit"> {{ item.metric.unit }}</small
              ><span
                v-if="item.metric && item.metric.quality !== 'fresh'"
                class="hybrid-operation__reading-quality"
                >{{ qualityLabel(item.metric.quality) }}</span
              >
            </dd>
          </div>
        </dl>
      </section>
    </div>
    <div class="hybrid-operation__condition">
      <span v-for="item in conditions" :key="item.name"
        >{{ item.label
        }}<strong
          >{{ item.metric?.value ?? '—'
          }}<small v-if="item.metric?.unit"> {{ item.metric.unit }}</small
          ><span
            v-if="item.metric && item.metric.quality !== 'fresh'"
            class="hybrid-operation__reading-quality"
            >{{ qualityLabel(item.metric.quality) }}</span
          ></strong
        ></span
      >
    </div>
  </section>
  <details v-if="showPvGroups && pvGroups.length" class="hybrid-operation__pv">
    <summary>
      <span>Attached PV groups</span
      ><span class="hybrid-operation__count">{{ pvGroups.length }}</span>
    </summary>
    <div class="hybrid-operation__pv-grid">
      <div v-for="pv in pvGroups" :key="pv.instance_id">
        <h3>{{ pv.instance_name }}</h3>
        <DeviceReadings :metrics="pv.metrics" />
      </div>
    </div>
  </details>
</template>
<script setup lang="ts">
import { computed } from 'vue'
import { Lightning, Sunny, Connection } from '@element-plus/icons-vue'
import type { DeviceMetric } from '@/types/deviceCenter'
import { qualityLabel, normalizeProductName } from '@/utils/deviceCenter'
import DeviceReadings from './DeviceReadings.vue'
const props = withDefaults(
  defineProps<{
    metrics: DeviceMetric[]
    pvGroups: Array<{ instance_id: number; instance_name: string; metrics: DeviceMetric[] }>
    showPvGroups?: boolean
  }>(),
  { showPvGroups: true },
)
function find(name: string) {
  return props.metrics.find(
    (metric) => normalizeProductName(metric.name) === normalizeProductName(name),
  )
}
const sides = computed(() =>
  [
    {
      title: 'PV input',
      icon: Sunny,
      primary: find('PV Input Power'),
      readings: [
        { name: 'PV Energy Today', label: 'Energy today' },
        { name: 'PV Energy Total', label: 'Total energy' },
      ],
    },
    {
      title: 'AC output',
      icon: Lightning,
      primary: find('Inverter AC Output Power'),
      readings: [
        { name: 'Load Power', label: 'Load power' },
        { name: 'Inverter Output Frequency', label: 'Output frequency' },
      ],
    },
    {
      title: 'Battery',
      icon: Connection,
      primary: find('Battery Power'),
      readings: [
        { name: 'Battery SOC', label: 'State of charge' },
        { name: 'Battery Voltage', label: 'Voltage' },
        { name: 'Battery Current', label: 'Current' },
      ],
    },
  ].map((side) => ({
    ...side,
    readings: side.readings.map((item) => ({ ...item, metric: find(item.name) })),
  })),
)
const conditions = computed(() =>
  [
    { name: 'Heat Sink Temperature', label: 'Heat sink temperature' },
    { name: 'Operating Status', label: 'Operating status' },
    { name: 'Start Stop Status', label: 'Start / stop status' },
  ].map((item) => ({ ...item, metric: find(item.name) })),
)
</script>
<style scoped lang="scss">
.hybrid-operation {
  padding: 0.24rem;
  background: var(--vt-bg-glass);
  border-radius: var(--vt-radius-sm);
  border: 0.01rem solid var(--vt-border-color);
  h2,
  h3,
  dl,
  dd {
    margin: 0;
  }
  &__heading {
    display: flex;
    align-items: center;
    justify-content: space-between;
    h2 {
      font-size: var(--vt-font-size-md);
      font-weight: 600;
    }
    > span {
      font-size: var(--vt-font-size-xs);
      color: var(--vt-text-secondary);
    }
  }
  &__rail {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    margin: 0.24rem 0;
  }
  &__port {
    min-width: 0;
    padding: 0.08rem 0.28rem;
    border-left: 0.01rem solid var(--vt-border-color);
    &:first-child {
      padding-left: 0;
      border-left: 0;
    }
    &:last-child {
      padding-right: 0;
    }
    &.is-output {
      background: linear-gradient(
        180deg,
        color-mix(in srgb, var(--vt-color-chart-pv) 7%, transparent),
        transparent
      );
    }
    dl {
      display: flex;
      flex-wrap: wrap;
      gap: 0.16rem 0.28rem;
      > div {
        min-width: 0;
      }
    }
    dt {
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-xs);
      margin-bottom: 0.07rem;
    }
    dd {
      font-size: var(--vt-font-size-md);
      font-variant-numeric: tabular-nums;
      overflow-wrap: anywhere;
      small {
        font-size: var(--vt-font-size-xs);
        color: var(--vt-text-secondary);
      }
    }
  }
  &__port-title {
    display: flex;
    gap: 0.09rem;
    align-items: center;
    h3 {
      font-size: var(--vt-font-size-base);
      font-weight: 500;
    }
    .el-icon {
      font-size: 0.2rem;
      color: var(--vt-color-chart-pv);
    }
  }
  &__power {
    display: flex;
    gap: 0.08rem;
    align-items: baseline;
    flex-wrap: wrap;
    margin: 0.16rem 0 0.22rem;
    strong {
      font-size: 0.46rem;
      line-height: 1.15;
      font-weight: 600;
      font-variant-numeric: tabular-nums;
      overflow-wrap: anywhere;
    }
    span {
      color: var(--vt-text-secondary);
      font-size: var(--vt-font-size-sm);
    }
  }
  &__reading-quality {
    display: inline-block;
    margin-left: 0.07rem;
    color: var(--vt-color-warning);
    font-size: var(--vt-font-size-xs);
    font-weight: 400;
  }
  &__quality {
    display: block;
    color: var(--vt-text-secondary);
    font-size: var(--vt-font-size-xs);
    margin-top: -0.12rem;
    margin-bottom: 0.16rem;
  }
  &__condition {
    display: flex;
    flex-wrap: wrap;
    gap: 0.16rem 0.4rem;
    padding-top: 0.16rem;
    border-top: 0.01rem solid var(--vt-border-color-soft);
    font-size: var(--vt-font-size-xs);
    color: var(--vt-text-secondary);
    strong {
      font-weight: 500;
      color: var(--vt-text-regular);
      margin-left: 0.1rem;
    }
    small {
      font-size: inherit;
    }
  }
  &__pv {
    margin-top: 0.2rem;
    summary {
      display: flex;
      align-items: center;
      gap: 0.1rem;
      cursor: pointer;
      font-size: var(--vt-font-size-sm);
      padding: 0.12rem 0;
      &::before {
        content: '›';
        color: var(--vt-text-secondary);
      }
    }
    &[open] > summary::before {
      content: '⌄';
    }
  }
  &__count {
    color: var(--vt-text-secondary);
  }
  &__pv-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 0.18rem;
    padding: 0.12rem 0;
    > div {
      min-width: 0;
    }
    h3 {
      margin: 0 0 0.15rem;
      font-size: var(--vt-font-size-sm);
      font-weight: 500;
    }
  }
}
@media (max-width: 900px) {
  .hybrid-operation {
    &__rail {
      grid-template-columns: minmax(0, 1fr);
      gap: 0.2rem;
    }
    &__port {
      padding: 0.16rem 0 !important;
      border-left: 0;
      border-top: 0.01rem solid var(--vt-border-color);
      &:first-child {
        border-top: 0;
      }
    }
    &__pv-grid {
      grid-template-columns: minmax(0, 1fr);
    }
  }
}
</style>
