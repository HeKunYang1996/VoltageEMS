WITH groups AS (
    SELECT ordinal - 1 AS group_id, config->>'kind' AS kind, config->'points' AS points
    FROM jsonb_array_elements($1::jsonb) WITH ORDINALITY AS g(config, ordinal)
), keys AS (
    SELECT g.group_id, g.kind, k.*
    FROM groups g CROSS JOIN LATERAL jsonb_to_recordset(g.points)
        AS k(redis_key text, point_id text, factor double precision, state boolean)
), buckets AS (
    SELECT ordinal - 1 AS bucket, (bounds->>'start')::timestamptz AS start_at,
           (bounds->>'end')::timestamptz AS end_at
    FROM jsonb_array_elements($2::jsonb) WITH ORDINALITY AS b(bounds, ordinal)
),
bucket_index AS (
    SELECT array_agg(start_at ORDER BY bucket) AS starts FROM buckets
), bounds AS (
    SELECT MIN(start_at) AS start_at, MAX(end_at) AS end_at FROM buckets
), readings AS (
    SELECT DISTINCT ON (k.group_id, k.redis_key, k.point_id, COALESCE(h.source_time, h.time))
           k.*, COALESCE(h.source_time, h.time) AS time, CASE
               WHEN NOT (h.value > '-Infinity'::float8 AND h.value < 'Infinity'::float8)
                   THEN NULL
               WHEN k.kind = 'soc' AND h.value NOT BETWEEN 0 AND 100 THEN NULL
               WHEN k.kind = 'battery_state' AND h.value NOT IN (1, 2, 3) THEN NULL
               WHEN k.state AND h.value NOT IN (1, 2) THEN NULL
               ELSE h.value * k.factor END AS value
    FROM keys k JOIN history h USING (redis_key, point_id) CROSS JOIN bounds b
    WHERE h.time >= b.start_at - $3::bigint * INTERVAL '1 second'
      AND h.time <= b.end_at + INTERVAL '5 minutes'
      AND COALESCE(h.source_time, h.time) >= b.start_at - $3::bigint * INTERVAL '1 second'
      AND COALESCE(h.source_time, h.time) < b.end_at
    ORDER BY k.group_id, k.redis_key, k.point_id, COALESCE(h.source_time, h.time), h.time DESC,
             h.value DESC NULLS LAST
), samples AS (
    SELECT r.*, LEAD(time) OVER (PARTITION BY group_id, redis_key, point_id ORDER BY time) AS next_at
    FROM readings r
), spans AS (
    SELECT s.*, GREATEST(s.time, b.start_at) AS start_at,
           LEAST(s.next_at, s.time + $3::bigint * INTERVAL '1 second', b.end_at) AS end_at
    FROM samples s CROSS JOIN bounds b WHERE s.value IS NOT NULL
), group_sizes AS (
    SELECT group_id, COUNT(*) FILTER (WHERE NOT state) AS required_count FROM keys GROUP BY group_id
), events AS (
    SELECT group_id, event.at,
           event.sign * CASE WHEN state THEN 0 ELSE value::numeric END AS delta,
           event.sign * CASE WHEN state THEN value ELSE 0 END AS state_delta,
           CASE WHEN state THEN 0 ELSE event.sign END AS present,
           CASE WHEN state THEN event.sign ELSE 0 END AS state_present
    FROM spans CROSS JOIN LATERAL (VALUES (start_at, 1), (end_at, -1)) AS event(at, sign)
    WHERE end_at > start_at
    UNION ALL
    SELECT g.group_id, at, 0, 0, 0, 0
    FROM groups g CROSS JOIN buckets b CROSS JOIN LATERAL (VALUES (b.start_at), (b.end_at)) AS edge(at)
), events_at AS (
    SELECT group_id, at, SUM(delta) AS delta, SUM(state_delta) AS state_delta,
           SUM(present) AS present, SUM(state_present) AS state_present
    FROM events GROUP BY group_id, at
), steps AS (
    SELECT group_id, at, LEAD(at) OVER timeline AS next_at,
           (SUM(delta) OVER timeline)::float8 AS amount, SUM(state_delta) OVER timeline AS state,
           SUM(present) OVER timeline AS present, SUM(state_present) OVER timeline AS state_present
    FROM events_at WINDOW timeline AS (PARTITION BY group_id ORDER BY at)
), covered_spans AS (
    SELECT b.bucket, g.group_id, g.kind, s.amount, s.state, s.state_present,
           s.present = z.required_count AND s.present > 0 AS full_group,
           s.next_at >= b.end_at AS closes_bucket,
           EXTRACT(EPOCH FROM LEAST(b.end_at, s.next_at) - GREATEST(b.start_at, s.at))::float8 AS seconds
    FROM steps s
    JOIN groups g USING (group_id)
    JOIN group_sizes z USING (group_id)
    CROSS JOIN bucket_index i
    JOIN buckets b ON b.bucket = width_bucket(s.at, i.starts) - 1 AND s.at < b.end_at
    WHERE s.next_at IS NOT NULL
), durations AS (
    SELECT *,
        CASE WHEN kind = 'diesel_state' THEN full_group AND state_present = 1
                     AND state = 2 AND amount >= 0 ELSE full_group END AS valid,
        CASE
            WHEN kind = 'soc' THEN CASE WHEN amount < 20 THEN 1 WHEN amount <= 80 THEN 2 ELSE 3 END
            WHEN kind = 'battery_state' THEN ROUND(amount)::int
            WHEN kind = 'diesel_state' THEN CASE WHEN amount < 30 THEN 1 WHEN amount < 50 THEN 2
                     WHEN amount < 70 THEN 3 WHEN amount < 90 THEN 4 ELSE 5 END
        END AS band
    FROM covered_spans
), totals AS (
    SELECT bucket, group_id,
        SUM(seconds) FILTER (WHERE valid) AS covered,
        MAX(amount) FILTER (WHERE valid AND closes_bucket) AS last_value,
        SUM(GREATEST(amount, 0) * seconds) FILTER (WHERE valid) / 3600 AS positive,
        SUM(GREATEST(-amount, 0) * seconds) FILTER (WHERE valid) / 3600 AS negative,
        SUM(seconds) FILTER (WHERE state_present = 1) AS state_seconds,
        SUM(seconds) FILTER (WHERE state_present = 1 AND state = 2) AS running_seconds,
        SUM(seconds) FILTER (WHERE kind = 'diesel_state' AND full_group AND
            (amount < 0 OR (state_present = 1 AND state = 1 AND amount > 0))) AS conflicting_seconds,
        ARRAY[
            COALESCE(SUM(seconds) FILTER (WHERE valid AND band = 1), 0),
            COALESCE(SUM(seconds) FILTER (WHERE valid AND band = 2), 0),
            COALESCE(SUM(seconds) FILTER (WHERE valid AND band = 3), 0),
            COALESCE(SUM(seconds) FILTER (WHERE valid AND band = 4), 0),
            COALESCE(SUM(seconds) FILTER (WHERE valid AND band = 5), 0)
        ] AS bands
    FROM durations GROUP BY bucket, group_id
), observations AS (
    SELECT b.bucket, r.group_id, r.time, r.value,
           MIN(r.value) OVER series AS min_value, MAX(r.value) OVER series AS max_value
    FROM readings r CROSS JOIN bucket_index i
    JOIN buckets b ON b.bucket = width_bucket(r.time, i.starts) - 1 AND r.time < b.end_at
    WHERE r.value IS NOT NULL AND NOT r.state
    WINDOW series AS (PARTITION BY b.bucket, r.group_id)
), extremes AS (
    SELECT bucket, group_id, MIN(min_value) AS minimum,
           MIN(time) FILTER (WHERE value = min_value) AS minimum_time,
           MAX(max_value) AS maximum, MIN(time) FILTER (WHERE value = max_value) AS maximum_time,
           MIN(time) AS first_seen, MAX(time) AS last_seen
    FROM observations GROUP BY bucket, group_id
)
SELECT jsonb_build_object(
    'bucket', b.bucket, 'group', g.group_id, 'covered_seconds', COALESCE(t.covered, 0),
    'positive_hours', COALESCE(t.positive, 0), 'negative_hours', COALESCE(t.negative, 0),
    'state_seconds', COALESCE(t.state_seconds, 0), 'running_seconds', COALESCE(t.running_seconds, 0),
    'conflicting_seconds', COALESCE(t.conflicting_seconds, 0),
    'bands_seconds', COALESCE(t.bands, ARRAY[0, 0, 0, 0, 0]::float8[]),
    'minimum', e.minimum, 'minimum_time', e.minimum_time,
    'maximum', e.maximum, 'maximum_time', e.maximum_time,
    'first_seen', e.first_seen, 'last_seen', e.last_seen, 'last_value', t.last_value
) AS profile
FROM buckets b CROSS JOIN groups g
LEFT JOIN totals t USING (bucket, group_id)
LEFT JOIN extremes e USING (bucket, group_id)
ORDER BY g.group_id, b.bucket
