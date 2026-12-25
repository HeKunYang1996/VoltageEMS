use super::*;

const SOC_BANDS: [&str; 3] = ["<20%", "20–80%", ">80%"];

struct Battery {
    id: u32,
    name: String,
    soc: Option<Measurement>,
    power: Option<Measurement>,
    state: Option<Measurement>,
    capacity: Option<f64>,
}

#[derive(Serialize)]
pub(crate) struct BatterySummary {
    instance_id: u32,
    name: String,
    capacity_kwh: Option<f64>,
    soc_average: Option<f64>,
    soc_minimum: Option<Extreme>,
    soc_maximum: Option<Extreme>,
    soc_covered_hours: Option<f64>,
    equivalent_cycles: Option<f64>,
    discharged_kwh: Option<f64>,
    idle_hours: f64,
    charging_hours: f64,
    discharging_hours: f64,
    unknown_hours: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    daily: Vec<StorageDay>,
}

#[derive(Serialize)]
pub(crate) struct SiteSoc {
    capacity_kwh: Option<f64>,
    equivalent_cycles: Option<f64>,
    covered_hours: f64,
    expected_hours: f64,
    band_hours: [f64; 3],
    readings: Vec<(i64, Option<f64>)>,
}

#[derive(Clone, Copy, Serialize)]
struct Extreme {
    value: f64,
    time: DateTime<Utc>,
}

#[derive(Serialize)]
struct StorageDay {
    date: chrono::NaiveDate,
    end_date: chrono::NaiveDate,
    start_time: DateTime<Utc>,
    end_time: DateTime<Utc>,
    charge: DayEnergy,
    discharge: DayEnergy,
    soc_minimum: Option<Extreme>,
    soc_maximum: Option<Extreme>,
}

#[derive(Serialize)]
struct DayEnergy {
    value: Option<f64>,
    recorded_value: Option<f64>,
    covered_hours: f64,
    method: Option<&'static str>,
}

impl From<&common::statistics_history::HistoryEnergy> for DayEnergy {
    fn from(record: &common::statistics_history::HistoryEnergy) -> Self {
        Self {
            value: record.value,
            recorded_value: record.recorded_value,
            covered_hours: record.covered_seconds / 3600.0,
            method: record.recorded_value.map(|_| "counter"),
        }
    }
}

enum BatterySelectionError {
    MissingPoints(u32),
    UnknownBattery,
}

fn batteries(
    inventory: &Inventory,
    selected: Option<u32>,
) -> Result<Vec<Battery>, BatterySelectionError> {
    let batteries: Vec<_> = inventory
        .devices
        .iter()
        .filter(|device| {
            product_kind(&device.product_name) == DeviceKind::Battery
                && selected.is_none_or(|id| id == device.id)
        })
        .map(|device| {
            let points = device
                .points
                .as_ref()
                .ok_or(BatterySelectionError::MissingPoints(device.id))?;
            Ok(Battery {
                id: device.id,
                name: points.instance_name.clone(),
                soc: Measurement::find(device, &["SOC"], "%"),
                power: power_point(device, 3),
                state: Measurement::state(device, "Charge Discharge Status"),
                capacity: crate::statistics_energy::positive_property(
                    device,
                    "Max Capacity",
                    "kWh",
                ),
            })
        })
        .collect::<Result<_, BatterySelectionError>>()?;
    if selected.is_some() && batteries.is_empty() {
        return Err(BatterySelectionError::UnknownBattery);
    }
    Ok(batteries)
}

fn add_profile(
    groups: &mut Vec<ProfileGroup>,
    kind: ProfileKind,
    point: Option<&Measurement>,
) -> Option<usize> {
    let index = groups.len();
    groups.push(ProfileGroup {
        kind,
        points: vec![point?.profile_point(1.0, false)],
    });
    Some(index)
}

fn bands(records: &[HistoryProfile]) -> [f64; 3] {
    let mut hours = [0.0; 3];
    for profile in records {
        for (total, seconds) in hours.iter_mut().zip(&profile.bands_seconds) {
            *total += seconds / 3600.0;
        }
    }
    hours
}

fn extreme(value: Option<f64>, time: Option<DateTime<Utc>>) -> Option<Extreme> {
    Some(Extreme {
        value: value?,
        time: time?,
    })
}

fn storage_series(
    name: &str,
    battery: &Battery,
    count: usize,
    axis: usize,
    color: &str,
    data: Value,
) -> Value {
    let label = if count == 1 {
        name.to_owned()
    } else {
        format!("{name} · {}", battery.name)
    };
    json!({"name": label, "type": if axis == 0 { "bar" } else { "line" }, "showSymbol": false,
        "yAxisIndex": axis, "colorToken": color, "connectNulls": false, "instance_id": battery.id, "data": data})
}

pub(super) async fn storage_panel(
    client: &reqwest::Client,
    chart: StatisticsChart,
    range: Range,
    planned: Range,
    query: &StatisticsQuery,
    inventory: &Inventory,
) -> Result<Panel, AppError> {
    use crate::statistics_range::Granularity;

    let batteries = batteries(inventory, query.instance_id).map_err(|error| match error {
        BatterySelectionError::MissingPoints(id) => {
            unavailable(format!("Point definitions unavailable for instance {id}"))
        },
        BatterySelectionError::UnknownBattery => {
            invalid_query("Select a Battery instance in the saved station topology")
        },
    })?;
    let soc_profile = chart == StatisticsChart::SocProfile;
    let timeline = !soc_profile
        && match query.view {
            Some(StorageView::Timeline) => true,
            Some(StorageView::Daily) => false,
            None => {
                range.start.with_timezone(&range.zone).date_naive()
                    == (range.end - TimeDelta::milliseconds(1))
                        .with_timezone(&range.zone)
                        .date_naive()
                    && !matches!(query.granularity, Some(Granularity::Day))
            },
        };
    let profile_buckets = Buckets::new(
        range,
        planned,
        if timeline || soc_profile {
            query.granularity
        } else {
            Some(Granularity::Day)
        },
    );
    let energy_buckets = Buckets::new(range, planned, Some(Granularity::Day));
    let mut panel = bucket_panel(
        &profile_buckets,
        if timeline {
            "time_weighted_mean"
        } else if soc_profile {
            "state_duration"
        } else {
            "calendar_energy"
        },
    );

    let mut groups = Vec::new();
    let indices: Vec<_> = batteries
        .iter()
        .map(|battery| {
            let soc = add_profile(&mut groups, ProfileKind::Soc, battery.soc.as_ref());
            let state = add_profile(
                &mut groups,
                ProfileKind::BatteryState,
                battery.state.as_ref(),
            );
            let power = if timeline {
                add_profile(&mut groups, ProfileKind::Power, battery.power.as_ref())
            } else {
                None
            };
            (soc, state, power)
        })
        .collect();

    let capacity_kwh = complete_sum(batteries.iter().map(|battery| battery.capacity));
    let include_site = soc_profile && query.instance_id.is_none() && !batteries.is_empty();
    let site_index = if include_site {
        capacity_kwh.and_then(|total| {
            let points: Option<Vec<_>> = batteries
                .iter()
                .map(|battery| {
                    Some(
                        battery
                            .soc
                            .as_ref()?
                            .profile_point(battery.capacity? / total, false),
                    )
                })
                .collect();
            let index = groups.len();
            groups.push(ProfileGroup {
                kind: ProfileKind::Soc,
                points: points?,
            });
            Some(index)
        })
    } else {
        None
    };
    let meters = LoadMeters::new(inventory);
    let mut sources = overview_energy::sources(inventory, &meters);
    sources.retain(|source| {
        matches!(source.metric, Metric::Charge | Metric::Discharge)
            && query.instance_id.is_none_or(|id| source.id == id)
    });
    let (profiles, energy) = tokio::try_join!(
        profiles(client, &groups, &profile_buckets.items, query.sample_age()),
        overview_energy::fetch(client, &sources, &energy_buckets.items, range),
    )?;
    let (energy_sources, notes) = overview_energy::diagnostics(&sources, &energy);
    panel.sources.extend(energy_sources);
    panel.notes.extend(notes);
    let mut chart_series = Vec::new();
    let mut summaries = Vec::new();
    let duration_hours = (range.end - range.start).num_milliseconds() as f64 / 3_600_000.0;
    let times = profile_buckets.times();
    let clip = |index: Option<usize>| index.map_or(&[][..], |index| &profiles[index]);
    for (battery, (soc, state, power)) in batteries.iter().zip(indices) {
        if battery.capacity.is_none() {
            panel
                .notes
                .push(format!("Max Capacity missing for battery {}", battery.id));
        }
        for (name, point, index) in [
            ("SOC", &battery.soc, soc),
            ("Charge Discharge Status", &battery.state, state),
            ("Battery Power", &battery.power, power),
        ] {
            if point.is_none() {
                panel.notes.push(format!(
                    "{name} measurement missing for battery {}",
                    battery.id
                ));
            }
            if let Some(index) = index {
                panel.sources.push(profile_meta(
                    name,
                    battery.id,
                    "Battery DC side",
                    point.as_ref(),
                    clip(Some(index)),
                    &profile_buckets.items,
                ));
            }
        }
        let soc = clip(soc);
        let [idle_hours, charging_hours, discharging_hours] = bands(clip(state));
        let covered = soc.iter().map(|p| p.covered_seconds).sum::<f64>() / 3600.0;
        let [charge, discharge] = [Metric::Charge, Metric::Discharge].map(|metric| {
            sources
                .iter()
                .position(|s| s.id == battery.id && s.metric == metric)
                .map_or(&[][..], |index| &energy[index])
        });
        let discharged_kwh = complete_sum(discharge.iter().map(|p| p.value));
        let mut daily = Vec::new();
        if soc_profile {
            panel.empty &= covered == 0.0;
            let values = (covered > 0.0).then(|| bands(soc));
            chart_series.push(json!({"name": battery.name, "instance_id": battery.id,
                "type": "bar", "colorToken": "chart.ess", "data": values.map_or([None; 3], |v| v.map(Some))}));
        } else if timeline {
            let power = clip(power);
            for (name, color, axis) in [
                ("Charge", "color.primary", 0),
                ("Discharge", "chart.ess", 0),
                ("SOC", "chart.pv", 1),
            ] {
                let values: Vec<_> = profile_buckets
                    .items
                    .iter()
                    .enumerate()
                    .map(|(i, b)| {
                        if name == "SOC" {
                            return soc.get(i)?.last_value;
                        }
                        let entry = power.get(i)?;
                        fully_covered(entry, b).then(|| {
                            let integral = if name == "Charge" {
                                entry.positive_hours
                            } else {
                                -entry.negative_hours
                            };
                            integral * 3600.0 / entry.covered_seconds
                        })
                    })
                    .collect();
                panel.empty &= values.iter().all(Option::is_none);
                chart_series.push(storage_series(
                    name,
                    battery,
                    batteries.len(),
                    axis,
                    color,
                    time_data(&times, &values),
                ));
            }
        } else {
            daily = energy_buckets
                .items
                .iter()
                .enumerate()
                .map(|(i, b)| StorageDay {
                    date: b.start.with_timezone(&range.zone).date_naive(),
                    end_date: (b.end - TimeDelta::milliseconds(1))
                        .with_timezone(&range.zone)
                        .date_naive(),
                    start_time: b.start,
                    end_time: b.end,
                    charge: charge
                        .get(i)
                        .map_or_else(|| DayEnergy::from(&Default::default()), DayEnergy::from),
                    discharge: discharge
                        .get(i)
                        .map_or_else(|| DayEnergy::from(&Default::default()), DayEnergy::from),
                    soc_minimum: soc.get(i).and_then(|p| extreme(p.minimum, p.minimum_time)),
                    soc_maximum: soc.get(i).and_then(|p| extreme(p.maximum, p.maximum_time)),
                })
                .collect();
            panel.empty &= daily.iter().all(|day| {
                day.charge.recorded_value.is_none() && day.discharge.recorded_value.is_none()
            });
            for (name, axis, color, values) in [
                (
                    "Charge",
                    0,
                    "color.primary",
                    daily.iter().map(|day| day.charge.value).collect::<Vec<_>>(),
                ),
                (
                    "Discharge",
                    0,
                    "chart.ess",
                    daily.iter().map(|day| day.discharge.value).collect(),
                ),
                (
                    "SOC min",
                    1,
                    "chart.pv",
                    daily
                        .iter()
                        .map(|day| day.soc_minimum.map(|v| v.value))
                        .collect(),
                ),
                (
                    "SOC max",
                    1,
                    "chart.dg",
                    daily
                        .iter()
                        .map(|day| day.soc_maximum.map(|v| v.value))
                        .collect(),
                ),
            ] {
                panel.empty &= values.iter().all(Option::is_none);
                chart_series.push(storage_series(
                    name,
                    battery,
                    batteries.len(),
                    axis,
                    color,
                    json!(values),
                ));
            }
        }
        summaries.push(BatterySummary {
            instance_id: battery.id,
            name: battery.name.clone(),
            capacity_kwh: battery.capacity,
            soc_average: (covered > 0.0)
                .then(|| soc.iter().map(|p| p.positive_hours).sum::<f64>() / covered),
            soc_minimum: soc
                .iter()
                .filter_map(|p| extreme(p.minimum, p.minimum_time))
                .min_by(|a, b| a.value.total_cmp(&b.value).then(a.time.cmp(&b.time))),
            soc_maximum: soc
                .iter()
                .filter_map(|p| extreme(p.maximum, p.maximum_time))
                .min_by(|a, b| b.value.total_cmp(&a.value).then(a.time.cmp(&b.time))),
            soc_covered_hours: battery.soc.as_ref().map(|_| covered),
            discharged_kwh,
            equivalent_cycles: battery
                .capacity
                .zip(discharged_kwh)
                .map(|(capacity, energy)| energy / capacity),
            idle_hours,
            charging_hours,
            discharging_hours,
            unknown_hours: (duration_hours - idle_hours - charging_hours - discharging_hours)
                .max(0.0),
            daily,
        });
    }
    let site_soc = include_site.then(|| {
        let records = clip(site_index);
        let band_hours = bands(records);
        let discharge = complete_sum(summaries.iter().map(|b| b.discharged_kwh));
        SiteSoc {
            capacity_kwh,
            equivalent_cycles: capacity_kwh.zip(discharge).map(|(cap, kwh)| kwh / cap),
            covered_hours: band_hours.iter().sum(),
            expected_hours: duration_hours,
            band_hours,
            readings: profile_buckets
                .items
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    let value = records.get(i).and_then(|p| {
                        fully_covered(p, b).then(|| p.positive_hours * 3600.0 / p.covered_seconds)
                    });
                    (b.start.timestamp_millis(), value)
                })
                .collect(),
        }
    });
    let x = if soc_profile {
        json!({"type": "category", "data": SOC_BANDS})
    } else if timeline {
        json!({"type": "time"})
    } else {
        let labels: Vec<_> = energy_buckets
            .items
            .iter()
            .map(|b| {
                let start = b.start.with_timezone(&range.zone).date_naive();
                let end = (b.end - TimeDelta::milliseconds(1))
                    .with_timezone(&range.zone)
                    .date_naive();
                if start == end {
                    start.to_string()
                } else {
                    format!("{start}–{end}")
                }
            })
            .collect();
        json!({"type": "category", "data": labels})
    };
    let y = if soc_profile {
        json!([{"type":"value", "name":"h"}])
    } else {
        json!([{"type": "value", "name": if timeline {"kW"} else {"kWh"}},
            {"type": "value", "name": "%", "min": 0, "max": 100}])
    };
    panel.details = Some(StatisticsDetails::Storage {
        batteries: summaries,
        site_soc,
    });
    panel.option = cartesian(x, y, chart_series);
    Ok(panel)
}
