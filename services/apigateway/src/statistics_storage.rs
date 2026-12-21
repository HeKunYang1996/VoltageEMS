use super::*;

const SOC_BANDS: [&str; 3] = ["<20%", "20–80%", ">80%"];

struct Battery {
    id: u32,
    name: String,
    soc: Option<Measurement>,
    power: Option<Measurement>,
    charge: Option<Measurement>,
    discharge: Option<Measurement>,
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

enum BatterySelectionError {
    UnknownBattery,
    MissingPoints(u32),
}

fn batteries(
    inventory: &Inventory,
    selected: Option<u32>,
) -> Result<Vec<Battery>, BatterySelectionError> {
    let mut found = Vec::new();
    for device in &inventory.devices {
        if product_kind(&device.product_name) != DeviceKind::Battery
            || selected.is_some_and(|id| id != device.id)
        {
            continue;
        }
        let points = device
            .points
            .as_ref()
            .ok_or(BatterySelectionError::MissingPoints(device.id))?;
        found.push(Battery {
            id: device.id,
            name: points.instance_name.clone(),
            soc: Measurement::find(device, &["SOC"], "%"),
            power: power_point(device, 3),
            charge: Measurement::find(device, &["Charge Energy"], "kWh"),
            discharge: Measurement::find(device, &["Discharge Energy"], "kWh"),
            capacity: crate::statistics_energy::positive_property(device, "Max Capacity", "kWh"),
        });
    }
    if selected.is_some() && found.is_empty() {
        return Err(BatterySelectionError::UnknownBattery);
    }
    Ok(found)
}

pub(super) async fn storage_panel(
    client: &reqwest::Client,
    chart: StatisticsChart,
    range: Range,
    query: &StatisticsQuery,
    inventory: &Inventory,
) -> Result<Panel, AppError> {
    let batteries = batteries(inventory, query.instance_id).map_err(|error| match error {
        BatterySelectionError::UnknownBattery => {
            invalid_query("Select a Battery instance in the saved station topology")
        },
        BatterySelectionError::MissingPoints(id) => {
            unavailable(format!("Point definitions unavailable for instance {id}"))
        },
    })?;
    let profile = chart == StatisticsChart::SocProfile;
    let default_daily = query.granularity.is_none()
        && range.start.with_timezone(&range.zone).date_naive()
            != (range.end - TimeDelta::milliseconds(1))
                .with_timezone(&range.zone)
                .date_naive();
    let daily = !profile
        && match query.view {
            Some(StorageView::Daily) => true,
            Some(StorageView::Timeline) => false,
            None => default_daily || matches!(query.granularity, Some(Granularity::Day)),
        };
    if !profile && !daily {
        return timeline(client, range, query.granularity, &batteries).await;
    }

    let soc_keys = history_keys(batteries.iter().filter_map(|b| b.soc.as_ref()));
    let energy_keys = history_keys(
        batteries
            .iter()
            .flat_map(|b| [&b.charge, &b.discharge])
            .flatten(),
    );
    let power_keys = history_keys(batteries.iter().filter_map(|b| b.power.as_ref()));
    let (soc_hours, soc_days, counter_hours, power_days) = tokio::try_join!(
        async {
            if profile {
                fetch_history(client, &soc_keys, range, Some(HOUR), None).await
            } else {
                Ok(History::new())
            }
        },
        fetch_daily_history(client, &soc_keys, range, Some("soc_profile")),
        fetch_history(client, &energy_keys, range, Some(HOUR), Some("counter")),
        fetch_daily_history(client, &power_keys, range, Some("profile")),
    )?;
    let hours: Vec<_> = ticks(range, HOUR).collect();
    let groups = date_groups(&hours, range);
    let labels: Vec<_> = groups.keys().map(ToString::to_string).collect();
    let mut panel = Panel {
        interval: profile.then_some(HOUR),
        aggregation: Some(if profile { "last" } else { "daily" }),
        ..Panel::default()
    };
    let mut chart_series = Vec::new();
    let summaries: Vec<_> = batteries.iter().map(|battery| {
        let soc_extrema: BTreeMap<_, _> = battery.soc.as_ref()
            .and_then(|point| soc_days.get(&point.key))
            .into_iter().flat_map(|series| &series.data)
            .filter_map(|sample| Some((sample.time.with_timezone(&range.zone).date_naive(), sample.profile.as_ref()?)))
            .collect();
        let power_profile: BTreeMap<_, _> = battery.power.as_ref()
            .and_then(|point| power_days.get(&point.key))
            .into_iter().flat_map(|series| &series.data)
            .filter_map(|sample| Some((sample.time.with_timezone(&range.zone).date_naive(), sample.profile.as_ref()?)))
            .collect();

        let charge = counter_samples(battery.charge.as_ref(), &counter_hours, range);
        let discharge = counter_samples(battery.discharge.as_ref(), &counter_hours, range);
        for (series, point) in [("charge", &battery.charge), ("discharge", &battery.discharge)] {
            panel.sources.push(source_meta(series, battery.id, "Battery DC side", point.as_ref(),
                &counter_hours, hours.len(), |sample| point.as_ref().is_some_and(|p| counter_value(p, sample, range, HOUR).is_some())));
        }
        panel.sources.push(source_meta("soc", battery.id, "Battery DC side", battery.soc.as_ref(),
            &soc_days, groups.len(), |s| s.profile.as_ref().is_some_and(|p| p.minimum.is_some())));
        if daily {
            panel.sources.push(source_meta("battery_power", battery.id, "Battery DC side", battery.power.as_ref(),
                &power_days, groups.len(), |s| s.profile.as_ref().is_some_and(|p| p.covered_seconds > 0.0)));
        }
        let days: Vec<_> = groups.iter().map(|(&date, indices)| {
            let starts: Vec<_> = indices.iter().map(|&i| hours[i]).collect();
            let power = power_profile.get(&date).copied();
            let soc = soc_extrema.get(&date).copied();
            StorageDay {
                date,
                charge: day_energy(&charge, &starts, power, battery.power.as_ref(), true, range),
                discharge: day_energy(&discharge, &starts, power, battery.power.as_ref(), false, range),
                soc_minimum: soc.and_then(|s| extreme(s.minimum, s.minimum_time)),
                soc_maximum: soc.and_then(|s| extreme(s.maximum, s.maximum_time)),
            }
        }).collect();
        let soc_covered_seconds: f64 = soc_extrema.values().map(|profile| profile.covered_seconds).sum();
        let weighted_soc_hours: f64 = soc_extrema.values().map(|profile| profile.positive_hours).sum();
        let capacity = battery.capacity;
        let discharged_kwh = complete_sum(days.iter().map(|day| day.discharge.value));
        let equivalent_cycles = capacity.zip(discharged_kwh)
            .map(|(capacity, energy)| energy / capacity).filter(|value| value.is_finite());
        if capacity.is_none() {
            panel.notes.push(format!("Max Capacity missing for battery {}", battery.id));
        }
        if battery.soc.is_none() {
            panel.notes.push(format!("SOC measurement missing for battery {}", battery.id));
        }
        if battery.power.is_none() {
            panel.notes.push(format!("Battery Power measurement missing for battery {}", battery.id));
        }
        if profile {
            let mut bands = [0.0; 3];
            for sample in battery.soc.as_ref().and_then(|point| soc_hours.get(&point.key)).into_iter().flat_map(|s| &s.data) {
                let Some(value) = sample.value.filter(|value| (0.0..=100.0).contains(value)) else { continue };
                let band = if value < 20.0 { 0 } else if value > 80.0 { 2 } else { 1 };
                bands[band] += bucket_hours(range, sample.time, HOUR);
                panel.empty = false;
            }
            chart_series.push(json!({"name": battery.name, "type": "bar", "colorToken": "chart.ess", "data": bands}));
        } else {
            for (name, unit_index, color, values) in [
                ("Charge", 0, "color.primary", days.iter().map(|day| day.charge.value).collect::<Vec<_>>()),
                ("Discharge", 0, "chart.ess", days.iter().map(|day| day.discharge.value).collect()),
                ("SOC min", 1, "chart.pv", days.iter().map(|day| day.soc_minimum.map(|v| v.value)).collect()),
                ("SOC max", 1, "chart.dg", days.iter().map(|day| day.soc_maximum.map(|v| v.value)).collect()),
            ] {
                panel.empty &= values.iter().all(Option::is_none);
                chart_series.push(storage_series(name, battery, batteries.len(), unit_index, color, json!(values)));
            }
        }
        BatterySummary {
            instance_id: battery.id, name: battery.name.clone(), capacity_kwh: capacity,
            soc_average: (soc_covered_seconds > 0.0).then(|| weighted_soc_hours * 3600.0 / soc_covered_seconds),
            soc_minimum: days.iter().filter_map(|d| d.soc_minimum).min_by(|a,b| a.value.total_cmp(&b.value).then(a.time.cmp(&b.time))),
            soc_maximum: days.iter().filter_map(|d| d.soc_maximum).min_by(|a,b| b.value.total_cmp(&a.value).then(a.time.cmp(&b.time))),
            soc_covered_hours: Some(soc_covered_seconds / 3600.0), equivalent_cycles, discharged_kwh,
            daily: if daily { days } else { Vec::new() },
        }
    }).collect();
    let site_soc = (profile && query.instance_id.is_none() && !batteries.is_empty())
        .then(|| site_soc(&batteries, &summaries, &soc_hours, range));
    panel.details = Some(StatisticsDetails::Storage {
        batteries: summaries,
        site_soc,
    });
    panel.option = if profile {
        cartesian(
            json!({"type": "category", "data": SOC_BANDS}),
            json!([{"type": "value", "name": "h"}]),
            chart_series,
        )
    } else {
        cartesian(
            json!({"type": "category", "data": labels}),
            storage_axes("kWh"),
            chart_series,
        )
    };
    Ok(panel)
}

fn site_soc(
    batteries: &[Battery],
    summaries: &[BatterySummary],
    history: &History,
    range: Range,
) -> SiteSoc {
    let capacity_kwh = complete_sum(batteries.iter().map(|b| b.capacity));
    let discharge = complete_sum(summaries.iter().map(|b| b.discharged_kwh));
    let equivalent_cycles = capacity_kwh
        .zip(discharge)
        .map(|(capacity, kwh)| kwh / capacity);
    let values: Vec<BTreeMap<_, _>> = batteries
        .iter()
        .map(|b| {
            b.soc
                .as_ref()
                .and_then(|m| history.get(&m.key))
                .into_iter()
                .flat_map(|s| &s.data)
                .filter_map(|s| {
                    let value = s.value.filter(|value| (0.0..=100.0).contains(value))?;
                    Some((s.time, (value * b.capacity?, s.observed_at?)))
                })
                .collect()
        })
        .collect();
    let mut band_hours = [0.0; 3];
    let readings = ticks(range, HOUR)
        .map(|time| {
            let value = (|| {
                let capacity = capacity_kwh?;
                let mut taken = values.iter().map(|series| series.get(&time).copied());
                let (initial, initial_time) = taken.next()??;
                let (sum, first, last) = taken.try_fold(
                    (initial, initial_time, initial_time),
                    |(sum, first, last), reading| {
                        let (weighted, at) = reading?;
                        Some((sum + weighted, first.min(at), last.max(at)))
                    },
                )?;
                (last - first <= TimeDelta::minutes(5))
                    .then_some(sum / capacity)
                    .filter(|value| value.is_finite())
            })();
            if let Some(value) = value {
                let band = if value < 20.0 {
                    0
                } else if value > 80.0 {
                    2
                } else {
                    1
                };
                band_hours[band] += bucket_hours(range, time, HOUR);
            }
            (time.timestamp_millis(), value)
        })
        .collect();
    SiteSoc {
        capacity_kwh,
        equivalent_cycles,
        covered_hours: band_hours.iter().sum(),
        expected_hours: (range.end - range.start).num_milliseconds() as f64 / 3_600_000.0,
        band_hours,
        readings,
    }
}

fn counter_samples(
    point: Option<&Measurement>,
    history: &History,
    range: Range,
) -> BTreeMap<DateTime<Utc>, f64> {
    let Some(point) = point else {
        return BTreeMap::new();
    };
    history
        .get(&point.key)
        .into_iter()
        .flat_map(|series| &series.data)
        .filter_map(|sample| Some((sample.time, counter_value(point, sample, range, HOUR)?)))
        .collect()
}

fn day_energy(
    samples: &BTreeMap<DateTime<Utc>, f64>,
    times: &[DateTime<Utc>],
    power: Option<&crate::routes_charts::BucketProfile>,
    point: Option<&Measurement>,
    charging: bool,
    range: Range,
) -> DayEnergy {
    let mut covered_hours = 0.0;
    let mut recorded = 0.0;
    let mut count = 0;
    for &time in times {
        if let Some(value) = samples.get(&time) {
            covered_hours += bucket_hours(range, time, HOUR);
            recorded += value;
            count += 1;
        }
    }
    if count > 0 {
        return DayEnergy {
            value: (count == times.len()).then_some(recorded),
            recorded_value: Some(recorded),
            covered_hours,
            method: Some("counter"),
        };
    }
    if let Some((power, point)) = power
        .filter(|profile| profile.covered_seconds > 0.0)
        .zip(point)
    {
        let requested: f64 = times
            .iter()
            .map(|&time| bucket_hours(range, time, HOUR))
            .sum();
        let covered_hours = power.covered_seconds / 3600.0;
        let recorded_value = point.value(if charging {
            power.positive_hours
        } else {
            power.negative_hours
        });
        return DayEnergy {
            value: (covered_hours >= requested - 1e-6)
                .then_some(recorded_value)
                .flatten(),
            recorded_value,
            covered_hours,
            method: Some("power_integration"),
        };
    }
    DayEnergy {
        value: None,
        recorded_value: None,
        covered_hours: 0.0,
        method: None,
    }
}

fn extreme(value: Option<f64>, time: Option<DateTime<Utc>>) -> Option<Extreme> {
    Some(Extreme {
        value: value?,
        time: time?,
    })
}

fn storage_axes(power_unit: &str) -> Value {
    json!([{"type": "value", "name": power_unit}, {"type": "value", "name": "%", "min": 0, "max": 100}])
}

fn storage_series(
    name: &str,
    battery: &Battery,
    count: usize,
    axis: usize,
    color: &str,
    data: Value,
) -> Value {
    let name = if count == 1 {
        name.to_owned()
    } else {
        format!("{name} · {}", battery.name)
    };
    json!({"name": name, "type": if axis == 0 { "bar" } else { "line" }, "showSymbol": false,
        "yAxisIndex": axis, "colorToken": color, "instance_id": battery.id, "data": data})
}

async fn timeline(
    client: &reqwest::Client,
    range: Range,
    granularity: Option<Granularity>,
    batteries: &[Battery],
) -> Result<Panel, AppError> {
    let (interval, _, coarsened) = display_interval(granularity, range);
    let keys = history_keys(batteries.iter().flat_map(|b| [&b.soc, &b.power]).flatten());
    let history = fetch_history(client, &keys, range, interval, None).await?;
    let times: Vec<_> = interval
        .map(|step| ticks(range, step).collect())
        .unwrap_or_default();
    let x = if interval.is_some() {
        json!({"type": "category", "data": time_labels(&times, range)})
    } else {
        json!({"type": "time"})
    };
    let mut chart_series = Vec::new();
    let mut panel = Panel {
        interval,
        aggregation: Some(if interval.is_some() { "last" } else { "raw" }),
        truncated: coarsened || history.values().any(|series| series.truncated),
        ..Panel::default()
    };
    note_coarsening(&mut panel, coarsened);
    for battery in batteries {
        for (key, point) in [("battery_power", &battery.power), ("soc", &battery.soc)] {
            panel.sources.push(source_meta(
                key,
                battery.id,
                "Battery DC side",
                point.as_ref(),
                &history,
                times.len(),
                |s| s.value.is_some(),
            ));
            if point.is_none() {
                panel.notes.push(format!(
                    "{key} measurement missing for battery {}",
                    battery.id
                ));
            }
        }
        for (name, point, axis, color, direction) in [
            ("Charge", &battery.power, 0, "color.primary", 1),
            ("Discharge", &battery.power, 0, "chart.ess", -1),
            ("SOC", &battery.soc, 1, "chart.pv", 0),
        ] {
            let point_series = point.as_ref().and_then(|p| Some((p, history.get(&p.key)?)));
            let values: Vec<_> = match point_series {
                Some((point, series)) => series
                    .data
                    .iter()
                    .map(|s| {
                        let value = point.value(s.value?)?;
                        match direction {
                            1 => Some(value.max(0.0)),
                            -1 => Some(value.min(0.0)),
                            _ => (0.0..=100.0).contains(&value).then_some(value),
                        }
                    })
                    .collect(),
                None => vec![None; times.len()],
            };
            panel.empty &= values.iter().all(Option::is_none);
            let data = if interval.is_some() {
                json!(values)
            } else {
                point_series.map_or_else(
                    || json!([]),
                    |(_, series)| {
                        time_data(
                            &series
                                .data
                                .iter()
                                .map(|sample| sample.time)
                                .collect::<Vec<_>>(),
                            &values,
                        )
                    },
                )
            };
            chart_series.push(storage_series(
                name,
                battery,
                batteries.len(),
                axis,
                color,
                data,
            ));
        }
    }
    panel.option = cartesian(x, storage_axes("kW"), chart_series);
    Ok(panel)
}
