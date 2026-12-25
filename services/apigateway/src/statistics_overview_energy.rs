use std::{collections::HashSet, time::Duration};

use common::{
    AppError, SuccessResponse,
    statistics_history::{
        CounterSource, EnergyRequest, EnergyResponse, HistoryBucket, HistoryCounter, HistoryEnergy,
    },
};
use futures::{StreamExt, TryStreamExt, stream};

use crate::{
    homepage_devices::{DeviceKind, Inventory, product_kind},
    routes_charts::{ChartSourceMeta, SourceRange, unavailable},
    statistics_energy::{
        EnergyData, METRICS, Measurement, Metric, complete_sum, positive_property,
    },
    statistics_range::{Range, midnight},
};

pub(super) struct OverviewSource {
    pub(super) id: u32,
    pub(super) metric: Metric,
    pub(super) boundary: &'static str,
    pub(super) primary: Option<Measurement>,
    pub(super) backup: Option<Measurement>,
    pub(super) fuel_rate: Option<f64>,
    pub(super) rated_power: Option<f64>,
}

pub(super) struct LoadMeters {
    pub(super) excluded: HashSet<u32>,
    pub(super) incomplete: bool,
    pub(super) notes: Vec<String>,
}

impl LoadMeters {
    pub(super) fn new(inventory: &Inventory) -> Self {
        let mut excluded = HashSet::new();
        let mut notes = Vec::new();
        for device in &inventory.devices {
            if product_kind(&device.product_name) != DeviceKind::Load {
                continue;
            }
            let meters: HashSet<_> = inventory
                .load_connections
                .iter()
                .filter_map(|&(meter, load)| (load == device.id).then_some(meter))
                .collect();
            if meters.is_empty() {
                notes.push(format!(
                    "Load instance {} is missing a load meter",
                    device.id
                ));
            } else if meters.len() > 1 {
                let mut meter_ids: Vec<_> = meters.iter().copied().collect();
                meter_ids.sort_unstable();
                notes.push(format!(
                    "Overlapping meter assignments for Load instance {}: {:?}",
                    device.id, meter_ids
                ));
                excluded.extend(meters);
            }
        }
        for &(a, b) in &inventory.linked_load_meters {
            if excluded.insert(a) | excluded.insert(b) {
                notes.push(format!(
                    "Load meters {a} and {b} are linked without a distinct metering boundary"
                ));
            }
        }
        Self {
            excluded,
            incomplete: !notes.is_empty(),
            notes,
        }
    }

    pub(super) fn selects(&self, inventory: &Inventory, id: u32) -> bool {
        inventory.load_meters.contains(&id) && !self.excluded.contains(&id)
    }
}

pub(super) fn sources(inventory: &Inventory, meters: &LoadMeters) -> Vec<OverviewSource> {
    let mut found = Vec::new();
    for device in &inventory.devices {
        let mut add = |metric, boundary, primary: &[&str], daily: &[&str]| {
            let primary = Measurement::find(device, primary, "kWh");
            let backup = Measurement::find(device, daily, "kWh");
            let (primary, backup) = if primary.is_none() {
                (backup, None)
            } else {
                (primary, backup)
            };
            found.push(OverviewSource {
                id: device.id,
                metric,
                boundary,
                primary,
                backup,
                fuel_rate: (metric == Metric::Diesel)
                    .then(|| positive_property(device, "Fuel Consumption Rate", "L/kWh"))
                    .flatten(),
                rated_power: (metric == Metric::Diesel)
                    .then(|| positive_property(device, "Max Power", "kW"))
                    .flatten(),
            });
        };
        match product_kind(&device.product_name) {
            DeviceKind::Inverter | DeviceKind::Hybrid => {
                let total = ["PV Energy Total"];
                let daily = ["PV Energy Today", "PV Daily Energy"];
                if product_kind(&device.product_name) == DeviceKind::Hybrid
                    || Measurement::find(device, &total, "kWh").is_some()
                    || Measurement::find(device, &daily, "kWh").is_some()
                {
                    add(Metric::Pv, "PV DC input", &total, &daily);
                } else {
                    add(
                        Metric::Pv,
                        "PV AC output",
                        &["AC Energy Total", "Energy Total", "Total Energy"],
                        &["AC Daily Energy", "Energy Today"],
                    );
                }
            },
            DeviceKind::Meter if meters.selects(inventory, device.id) => add(
                Metric::Load,
                "Load AC input",
                &["AC Import Energy Total"],
                &["AC Import Daily Energy"],
            ),
            DeviceKind::Battery => {
                add(
                    Metric::Charge,
                    "Battery DC side",
                    &["Charge Energy"],
                    &["Daily Charge Energy"],
                );
                add(
                    Metric::Discharge,
                    "Battery DC side",
                    &["Discharge Energy"],
                    &["Daily Discharge Energy"],
                );
            },
            DeviceKind::Diesel => add(
                Metric::Diesel,
                "Generator AC output",
                &["AC Energy Total", "Diesel Energy"],
                &["AC Daily Energy"],
            ),
            _ => {},
        }
    }
    found
}

pub(super) fn comparable(sources: &[OverviewSource], metric: Metric) -> bool {
    let mut boundaries = sources
        .iter()
        .filter(|source| source.metric == metric)
        .map(|source| source.boundary);
    boundaries
        .next()
        .is_none_or(|first| boundaries.all(|boundary| boundary == first))
}

fn counter(point: &Measurement) -> HistoryCounter {
    HistoryCounter {
        redis_key: point.key.redis_key.clone(),
        point_id: point.key.point_id.clone(),
        factor: point.factor,
        daily: point.daily,
    }
}

pub(super) async fn fetch(
    client: &reqwest::Client,
    sources: &[OverviewSource],
    buckets: &[HistoryBucket],
    range: Range,
) -> Result<Vec<Vec<HistoryEnergy>>, AppError> {
    let counters: Vec<_> = sources
        .iter()
        .map(|source| {
            Some(CounterSource {
                primary: counter(source.primary.as_ref()?),
                backup: source.backup.as_ref().map(counter),
            })
        })
        .collect();
    fetch_counters(client, &counters, buckets, range).await
}

pub(crate) async fn fetch_counters(
    client: &reqwest::Client,
    counters: &[Option<CounterSource>],
    buckets: &[HistoryBucket],
    range: Range,
) -> Result<Vec<Vec<HistoryEnergy>>, AppError> {
    let mut all = vec![vec![HistoryEnergy::default(); buckets.len()]; counters.len()];
    let active: Vec<_> = counters
        .iter()
        .enumerate()
        .filter_map(|(index, source)| Some((index, source.clone()?)))
        .collect();
    let base = std::env::var("HISSRV_URL").unwrap_or_else(|_| "http://localhost:6004".into());
    let url = format!(
        "{}/hisApi/data/statistics-energy",
        base.trim_end_matches('/')
    );
    let mut blocks = Vec::new();
    let mut at = 0;
    while let Some(first) = buckets.get(at) {
        let limit = first.start + chrono::TimeDelta::days(31);
        // A substitution is chosen for the whole local day. Shards only
        // meet at midnight so a chart boundary can't change the source.
        let width = buckets[at..]
            .iter()
            .take(5000)
            .take_while(|bucket| bucket.end <= limit)
            .enumerate()
            .filter(|(index, bucket)| {
                at + index + 1 == buckets.len()
                    || midnight(
                        range.zone,
                        bucket.end.with_timezone(&range.zone).date_naive(),
                    ) == Some(bucket.end)
            })
            .map(|(index, _)| index + 1)
            .last()
            .unwrap_or(1);
        blocks.push(at..at + width);
        at += width;
    }
    let requests: Vec<_> = (0..active.len())
        .step_by(20)
        .flat_map(|start| blocks.iter().cloned().map(move |block| (start, block)))
        .collect();
    let mut responses = std::pin::pin!(
        stream::iter(requests)
            .map(|(start, block)| {
                let url = &url;
                let sources = &active[start..(start + 20).min(active.len())];
                async move {
                    let request = EnergyRequest {
                        buckets: buckets[block.clone()].to_vec(),
                        sources: sources.iter().map(|(_, source)| source.clone()).collect(),
                        time_zone: range.zone.name().to_owned(),
                        query_end: range.end,
                    };
                    let result = async {
                        client
                            .post(url)
                            .timeout(Duration::from_secs(22))
                            .json(&request)
                            .send()
                            .await?
                            .error_for_status()?
                            .json::<SuccessResponse<EnergyResponse>>()
                            .await
                    }
                    .await
                    .map_err(|error| {
                        tracing::warn!(%error, "Statistics counter query unavailable");
                        unavailable("Statistics energy history unavailable")
                    })?;
                    if !result.success
                        || result.data.energy.len() != sources.len() * block.len()
                        || result.data.energy.iter().enumerate().any(|(i, entry)| {
                            entry.source != i / block.len() || entry.bucket != i % block.len()
                        })
                    {
                        return Err(unavailable("Unexpected statistics energy response"));
                    }
                    Ok((sources, block.start, result.data.energy))
                }
            })
            .buffer_unordered(2)
    );
    while let Some((sources, bucket_offset, entries)) = responses.try_next().await? {
        for entry in entries {
            let (index, bucket) = (sources[entry.source].0, bucket_offset + entry.bucket);
            all[index][bucket] = entry;
        }
    }
    Ok(all)
}

pub(super) fn totals(
    sources: &[OverviewSource],
    values: &[Vec<HistoryEnergy>],
    buckets: &[HistoryBucket],
    incomplete_load: bool,
) -> EnergyData {
    let mixed = METRICS.map(|metric| !comparable(sources, metric));
    let mut complete = std::array::from_fn(|_| vec![None; buckets.len()]);
    let mut recorded = complete.clone();
    for (index, metric) in METRICS.into_iter().enumerate().filter(|(i, _)| !mixed[*i]) {
        let matching: Vec<_> = sources
            .iter()
            .zip(values)
            .filter_map(|(source, values)| (source.metric == metric).then_some(values))
            .collect();
        for i in 0..buckets.len() {
            if metric != Metric::Load || !incomplete_load {
                complete[index][i] = complete_sum(matching.iter().map(|v| v[i].value));
            }
            let mut quantities = matching.iter().filter_map(|v| v[i].recorded_value);
            recorded[index][i] = quantities
                .next()
                .map(|first| first + quantities.sum::<f64>());
        }
    }
    EnergyData {
        times: buckets.iter().map(|b| b.start).collect(),
        values: complete,
        mixed,
        recorded,
    }
}

pub(super) fn diagnostics(
    sources: &[OverviewSource],
    entries: &[Vec<HistoryEnergy>],
) -> (Vec<ChartSourceMeta>, Vec<String>) {
    let mut notes = Vec::new();
    let mut meta = Vec::new();
    for (source, blocks) in sources.iter().zip(entries) {
        if source.primary.is_none() {
            notes.push(format!(
                "No compatible {} counter for instance {}",
                source.metric.name(),
                source.id
            ));
        }
        if source.primary.as_ref().is_some_and(|point| point.daily) {
            notes.push(format!(
                "Using a daily {} counter for instance {}",
                source.metric.name(),
                source.id
            ));
        }
        if blocks.iter().any(|p| p.used_backup) {
            notes.push(format!(
                "Daily counter supplied {} for instance {}",
                source.metric.name(),
                source.id
            ));
        }
        for (backup, point) in [(false, &source.primary), (true, &source.backup)] {
            if backup && !blocks.iter().any(|p| p.used_backup) {
                continue;
            }
            let observations = || {
                blocks.iter().filter(|p| {
                    if backup {
                        p.used_backup
                    } else {
                        p.used_primary
                    }
                })
            };
            let sample_range = observations()
                .filter_map(|p| p.first_seen)
                .min()
                .zip(observations().filter_map(|p| p.last_seen).max())
                .map(|(start, end)| SourceRange { start, end });
            meta.push(ChartSourceMeta {
                series: source.metric.key(),
                instance_id: source.id,
                boundary: source.boundary,
                point_id: point.as_ref().map(|p| p.key.point_id.clone()),
                point_name: point.as_ref().map(|p| p.name.clone()),
                sample_range,
                covered_buckets: observations().filter(|p| p.value.is_some()).count(),
                expected_buckets: blocks.len(),
                covered_hours: Some(
                    observations().map(|p| p.covered_seconds).sum::<f64>() / 3600.0,
                ),
            });
        }
    }
    if METRICS.iter().any(|&metric| !comparable(sources, metric)) {
        notes.push(
            "Energy counters measuring different electrical boundaries cannot be combined".into(),
        );
    }
    (meta, notes)
}
