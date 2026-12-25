use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use voltage_rtdb::KeySpaceConfig;

use crate::homepage_devices::{Device, DeviceKind, Inventory, product_kind};
use crate::routes_charts::{HistoryPoint, HistorySeries, SeriesKey, unit_factor};
use crate::statistics_range::{Range, midnight};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Metric {
    Pv,
    Diesel,
    Load,
    Charge,
    Discharge,
}

pub(crate) const METRICS: [Metric; 5] = [
    Metric::Pv,
    Metric::Diesel,
    Metric::Load,
    Metric::Charge,
    Metric::Discharge,
];

impl Metric {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Pv => "pv",
            Self::Diesel => "diesel",
            Self::Load => "load",
            Self::Charge => "charge",
            Self::Discharge => "discharge",
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Pv => "PV",
            Self::Diesel => "DG",
            Self::Load => "Load",
            Self::Charge => "Charge",
            Self::Discharge => "Discharge",
        }
    }

    pub(crate) fn color(self) -> &'static str {
        match self {
            Self::Pv => "chart.pv",
            Self::Diesel => "chart.dg",
            Self::Load => "chart.load",
            Self::Charge => "color.primary",
            Self::Discharge => "chart.ess",
        }
    }
}

pub(crate) type History = HashMap<SeriesKey, HistorySeries>;

#[derive(Clone)]
pub(crate) struct Measurement {
    pub(crate) key: SeriesKey,
    pub(crate) factor: f64,
    pub(crate) daily: bool,
    pub(crate) name: String,
}

impl Measurement {
    pub(crate) fn find(device: &Device, names: &[&str], unit: &str) -> Option<Self> {
        let points = device.points.as_ref()?;
        names.iter().find_map(|name| {
            let point = points
                .measurements
                .iter()
                .find(|point| point.name.eq_ignore_ascii_case(name) && point.is_numeric())?;
            Some(Self {
                key: SeriesKey {
                    redis_key: KeySpaceConfig::production_cached()
                        .instance_measurement_key(device.id),
                    point_id: point.id.to_string(),
                },
                factor: unit_factor(point.unit.as_deref()?, unit)?,
                daily: name.contains("Today") || name.contains("Daily"),
                name: point.name.clone(),
            })
        })
    }

    pub(crate) fn state(device: &Device, name: &str) -> Option<Self> {
        let point = device
            .points
            .as_ref()?
            .measurements
            .iter()
            .find(|point| point.name.eq_ignore_ascii_case(name) && point.is_enum())?;
        Some(Self {
            key: SeriesKey {
                redis_key: KeySpaceConfig::production_cached().instance_measurement_key(device.id),
                point_id: point.id.to_string(),
            },
            factor: 1.0,
            daily: false,
            name: point.name.clone(),
        })
    }

    pub(crate) fn profile_point(
        &self,
        factor: f64,
        state: bool,
    ) -> common::statistics_history::ProfilePoint {
        common::statistics_history::ProfilePoint {
            redis_key: self.key.redis_key.clone(),
            point_id: self.key.point_id.clone(),
            factor: self.factor * factor,
            state,
        }
    }

    pub(crate) fn value(&self, value: f64) -> Option<f64> {
        let value = value * self.factor;
        value.is_finite().then_some(value)
    }
}

pub(crate) struct EnergySource {
    pub(crate) id: u32,
    pub(crate) metric: Metric,
    pub(crate) boundary: &'static str,
    pub(crate) point: Option<Measurement>,
}

pub(crate) fn energy_sources(inventory: &Inventory) -> Vec<EnergySource> {
    let mut result = Vec::new();
    for device in &inventory.devices {
        let mut add = |metric, boundary, names: &[&str]| {
            result.push(EnergySource {
                id: device.id,
                metric,
                boundary,
                point: Measurement::find(device, names, "kWh"),
            });
        };
        match product_kind(&device.product_name) {
            DeviceKind::Inverter => {
                let ac = [
                    "AC Energy Total",
                    "Energy Total",
                    "Total Energy",
                    "AC Daily Energy",
                    "Energy Today",
                ];
                let dc = ["PV Energy Total", "PV Energy Today", "PV Daily Energy"];
                let (boundary, names) = if Measurement::find(device, &dc, "kWh").is_some() {
                    ("PV DC input", dc.as_slice())
                } else {
                    ("PV AC output", ac.as_slice())
                };
                add(Metric::Pv, boundary, names);
            },
            DeviceKind::Hybrid => add(
                Metric::Pv,
                "PV DC input",
                &["PV Energy Total", "PV Energy Today", "PV Daily Energy"],
            ),
            DeviceKind::Battery => {
                add(
                    Metric::Charge,
                    "Battery DC side",
                    &["Charge Energy", "Daily Charge Energy"],
                );
                add(
                    Metric::Discharge,
                    "Battery DC side",
                    &["Discharge Energy", "Daily Discharge Energy"],
                );
            },
            DeviceKind::Diesel => add(
                Metric::Diesel,
                "Generator AC output",
                &["AC Energy Total", "Diesel Energy", "AC Daily Energy"],
            ),
            DeviceKind::Meter if inventory.load_meters.contains(&device.id) => add(
                Metric::Load,
                "Load AC input",
                &[
                    "AC Import Energy Total",
                    "Total Energy",
                    "AC Import Daily Energy",
                ],
            ),
            DeviceKind::Load if !inventory.metered_loads.contains(&device.id) => add(
                Metric::Load,
                "Load AC input",
                &["Load Energy Total", "Load Daily Energy"],
            ),
            _ => {},
        }
    }
    result
}

pub(crate) fn positive_property(device: &Device, name: &str, target: &str) -> Option<f64> {
    let property = device
        .points
        .as_ref()?
        .properties
        .iter()
        .find(|p| p.name == name)?;
    let raw = property.value.as_ref()?;
    let value = raw.as_f64().or_else(|| raw.as_str()?.trim().parse().ok())?;
    let unit = property
        .unit
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(target);
    let value = value * unit_factor(unit, target)?;
    (value.is_finite() && value > 0.0).then_some(value)
}

pub(crate) const POWER_CHANNELS: [(&str, &str, &str); 4] = [
    ("PV DC", "chart.pv", "PV DC input"),
    ("DG AC", "chart.dg", "Generator AC output"),
    ("Load AC", "chart.load", "Load AC input"),
    ("Battery DC", "chart.ess", "Battery DC side"),
];

pub(crate) fn power_channel(device: &Device, inventory: &Inventory) -> Option<usize> {
    match product_kind(&device.product_name) {
        DeviceKind::Inverter | DeviceKind::Hybrid => Some(0),
        DeviceKind::Diesel => Some(1),
        DeviceKind::Meter if inventory.load_meters.contains(&device.id) => Some(2),
        DeviceKind::Load if !inventory.metered_loads.contains(&device.id) => Some(2),
        DeviceKind::Battery => Some(3),
        _ => None,
    }
}

pub(crate) fn power_point(device: &Device, channel: usize) -> Option<Measurement> {
    let names: &[&str] = match channel {
        0 => &["DC Input Power", "PV Input Power"],
        1 => &["AC Power", "Diesel Power"],
        2 => &["AC Power", "Load Power"],
        3 => &["Battery Power"],
        _ => return None,
    };
    Measurement::find(device, names, "kW")
}

pub(crate) fn source_notes(sources: &[EnergySource]) -> Vec<String> {
    let mut notes: Vec<_> = sources
        .iter()
        .filter(|s| s.point.is_none())
        .map(|s| {
            format!(
                "No compatible {} energy counter for instance {}",
                s.metric.name(),
                s.id
            )
        })
        .collect();
    if METRICS.iter().copied().any(|m| {
        !combine_sources(sources, m) && sources.iter().filter(|s| s.metric == m).count() > 1
    }) {
        notes.push(
            "Energy counters measuring different electrical boundaries cannot be combined"
                .to_owned(),
        );
    }
    notes
}

pub(crate) fn combine_sources(sources: &[EnergySource], metric: Metric) -> bool {
    let mut sources = sources.iter().filter(|s| s.metric == metric);
    sources
        .next()
        .is_some_and(|first| sources.all(|s| s.boundary == first.boundary))
}

pub(crate) fn counter_value(
    point: &Measurement,
    sample: &HistoryPoint,
    range: Range,
    seconds: i64,
) -> Option<f64> {
    let value = sample.value.or_else(|| {
        let reset = sample.counter_reset.as_ref()?;
        if !point.daily {
            return None;
        }
        let date = reset.time.with_timezone(&range.zone).date_naive();
        let boundary = midnight(range.zone, date)?;
        if sample.time == boundary && reset.time - boundary <= TimeDelta::minutes(5) {
            Some(reset.value)
        } else if reset.time == boundary && reset.time == range.bucket_end(sample.time, seconds) {
            reset.increase_before
        } else {
            None
        }
    })?;
    point.value(value)
}

pub(crate) struct EnergyData {
    pub(crate) times: Vec<DateTime<Utc>>,
    pub(crate) values: [Vec<Option<f64>>; 5],
    pub(crate) mixed: [bool; 5],
    pub(crate) recorded: [Vec<Option<f64>>; 5],
}

impl EnergyData {
    pub(crate) fn new(
        sources: &[EnergySource],
        history: &History,
        range: Range,
        interval: Option<i64>,
    ) -> Self {
        let source_values: Vec<_> = sources
            .iter()
            .map(|source| {
                let Some(point) = &source.point else {
                    return BTreeMap::new();
                };
                let Some(series) = history.get(&point.key) else {
                    return BTreeMap::new();
                };
                if let Some(seconds) = interval {
                    series
                        .data
                        .iter()
                        .map(|sample| (sample.time, counter_value(point, sample, range, seconds)))
                        .collect()
                } else {
                    raw_deltas(point, series, range)
                }
            })
            .collect();
        let times: Vec<_> = match interval {
            Some(seconds) => ticks(range, seconds).collect(),
            None => {
                let mut times: Vec<_> = source_values
                    .iter()
                    .flat_map(|series| series.keys().copied())
                    .collect();
                times.sort_unstable();
                times.dedup();
                times
            },
        };
        let values = METRICS.map(|metric| {
            if !combine_sources(sources, metric) {
                return vec![None; times.len()];
            }
            let matching: Vec<_> = sources
                .iter()
                .zip(&source_values)
                .filter(|(s, _)| s.metric == metric)
                .map(|(_, values)| values)
                .collect();
            times
                .iter()
                .map(|time| {
                    complete_sum(
                        matching
                            .iter()
                            .map(|series| series.get(time).copied().flatten()),
                    )
                })
                .collect()
        });
        let mixed = METRICS.map(|metric| {
            sources.iter().any(|s| s.metric == metric) && !combine_sources(sources, metric)
        });
        let recorded = METRICS.map(|metric| {
            if !combine_sources(sources, metric) {
                return vec![None; times.len()];
            }
            let matching: Vec<_> = sources
                .iter()
                .zip(&source_values)
                .filter_map(|(source, values)| (source.metric == metric).then_some(values))
                .collect();
            times
                .iter()
                .map(|time| {
                    sum_recorded(
                        matching
                            .iter()
                            .filter_map(|series| series.get(time).copied().flatten()),
                    )
                })
                .collect()
        });
        Self {
            times,
            values,
            mixed,
            recorded,
        }
    }

    pub(crate) fn recorded_total(&self, metric: Metric) -> Option<f64> {
        let index = METRICS.iter().position(|&candidate| candidate == metric)?;
        sum_recorded(self.recorded[index].iter().flatten().copied())
    }

    pub(crate) fn totals(&self) -> [Option<f64>; 5] {
        self.values
            .each_ref()
            .map(|values| complete_sum(values.iter().copied()))
    }
}

pub(crate) fn ticks(range: Range, seconds: i64) -> impl Iterator<Item = DateTime<Utc>> {
    range.parts(seconds).into_iter().flat_map(move |part| {
        std::iter::successors(Some(part.start), move |ts| {
            ts.checked_add_signed(TimeDelta::seconds(seconds))
        })
        .take_while(move |ts| *ts < part.end)
    })
}

pub(crate) fn complete_sum(values: impl IntoIterator<Item = Option<f64>>) -> Option<f64> {
    let mut values = values.into_iter();
    let first = values.next()??;
    let total = values.try_fold(first, |sum, value| Some(sum + value?))?;
    total.is_finite().then_some(total)
}

fn sum_recorded(mut values: impl Iterator<Item = f64>) -> Option<f64> {
    let total = values.next()? + values.sum::<f64>();
    total.is_finite().then_some(total)
}

fn raw_deltas(
    point: &Measurement,
    series: &HistorySeries,
    range: Range,
) -> BTreeMap<DateTime<Utc>, Option<f64>> {
    series
        .data
        .windows(2)
        .filter_map(|samples| {
            let [before, after] = samples else {
                return None;
            };
            if after.time < range.start || after.time >= range.end {
                return None;
            }
            let diff = before
                .value
                .zip(after.value)
                .and_then(|(before_value, after_value)| {
                    let duration = after.time - before.time;
                    if series.truncated
                        || duration <= TimeDelta::zero()
                        || duration > TimeDelta::minutes(5)
                        || !before_value.is_finite()
                        || before_value < 0.0
                        || after_value < 0.0
                    {
                        return None;
                    }
                    if after_value >= before_value {
                        point.value(after_value - before_value)
                    } else {
                        let date = after.time.with_timezone(&range.zone).date_naive();
                        (point.daily
                            && midnight(range.zone, date)
                                .is_some_and(|boundary| before.time < boundary))
                        .then(|| point.value(after_value))
                        .flatten()
                    }
                });
            Some((after.time, diff))
        })
        .collect()
}

#[derive(Serialize)]
pub(crate) struct Indicator {
    key: &'static str,
    value: Option<f64>,
    unit: &'static str,
    change: Option<f64>,
    previous: Option<f64>,
    quality: &'static str,
    pub(crate) recorded_value: Option<f64>,
    covered_buckets: usize,
    recorded_buckets: usize,
    expected_buckets: usize,
}

pub(crate) fn indicators(current: &EnergyData, previous: Option<EnergyData>) -> Vec<Indicator> {
    let totals = current.totals();
    let previous = previous.map(|data| data.totals()).unwrap_or([None; 5]);
    METRICS
        .into_iter()
        .zip(totals)
        .enumerate()
        .zip(previous)
        .map(|((index, (metric, value)), previous)| {
            let covered_buckets = current.values[index].iter().flatten().count();
            let expected_buckets = current.times.len();
            let recorded_buckets = current.recorded[index].iter().flatten().count();
            let recorded_value = sum_recorded(current.recorded[index].iter().flatten().copied());
            let quality = if current.mixed[index] {
                "mixed_boundary"
            } else if value.is_some() {
                "complete"
            } else if recorded_value.is_some() {
                "partial"
            } else {
                "no_data"
            };
            let change = value.zip(previous).and_then(|(value, previous)| {
                (previous > 0.0)
                    .then(|| (value / previous - 1.0) * 100.0)
                    .filter(|v| v.is_finite())
            });
            Indicator {
                key: metric.key(),
                value,
                unit: "kWh",
                change,
                previous,
                quality,
                recorded_value,
                covered_buckets,
                recorded_buckets,
                expected_buckets,
            }
        })
        .collect()
}
