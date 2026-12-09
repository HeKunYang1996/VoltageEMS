import type { DeviceMetric } from '@/types/deviceCenter'
import { metricFor } from './deviceCenter'
export const hybridPreviewTimestamp = Date.now()
function metrics(rows: Array<[number, string, number | string, string]>): DeviceMetric[] {
  return rows.map(([id, name, value, unit]) =>
    metricFor(
      { measurement_id: id, name, unit },
      { values: { [id]: value }, timestamps: { [id]: hybridPreviewTimestamp } },
      hybridPreviewTimestamp,
    ),
  )
}
export const hybridPreviewMetrics = metrics([
  [1, 'Inverter AC Output Power', 24.5, 'kW'],
  [2, 'PV Input Power', 12.8, 'kW'],
  [3, 'Battery Power', -12.3, 'kW'],
  [4, 'Battery Voltage', 832, 'V'],
  [5, 'Battery Current', -14.8, 'A'],
  [6, 'Battery SOC', 78.5, '%'],
  [8, 'Load Power', 24.2, 'kW'],
  [11, 'Inverter Output Frequency', 60, 'Hz'],
  [13, 'Heat Sink Temperature', 35.2, '℃'],
  [15, 'PV Energy Today', 86.4, 'kWh'],
  [16, 'PV Energy Total', 18340.2, 'kWh'],
  [18, 'Battery Charge Energy Total', 1750.8, 'kWh'],
  [20, 'Battery Discharge Energy Total', 1600.4, 'kWh'],
  [27, 'Operating Status', 'running', ''],
  [28, 'Start Stop Status', 1, ''],
])
export const hybridPreviewProperties = [
  { property_id: 1, name: 'Rated AC Power', value: 50, unit: 'kW' },
  { property_id: 2, name: 'Rated AC Voltage', value: 480, unit: 'V' },
  { property_id: 3, name: 'Rated Frequency', value: 60, unit: 'Hz' },
  { property_id: 4, name: 'Max PV Input Power', value: 65, unit: 'kW' },
  { property_id: 5, name: 'Max PV Input Voltage', value: 1000, unit: 'V' },
  { property_id: 6, name: 'MPPT Count', value: 2, unit: '' },
  { property_id: 7, name: 'Nominal Battery Voltage', value: 832, unit: 'V' },
  { property_id: 8, name: 'Max Battery Charge Power', value: 30, unit: 'kW' },
  { property_id: 9, name: 'Max Battery Discharge Power', value: 30, unit: 'kW' },
]
export const hybridPreviewPvGroups = [
  {
    instance_id: -1,
    instance_name: 'PV Group 01',
    metrics: metrics([
      [7, 'PV Power', 7.2, 'kw'],
      [8, 'PV Voltage', 621.4, 'V'],
      [9, 'PV Current', 11.6, 'A'],
    ]),
  },
  {
    instance_id: -2,
    instance_name: 'PV Group 02',
    metrics: metrics([
      [7, 'PV Power', 5.6, 'kw'],
      [8, 'PV Voltage', 618.7, 'V'],
      [9, 'PV Current', 9.1, 'A'],
    ]),
  },
]
