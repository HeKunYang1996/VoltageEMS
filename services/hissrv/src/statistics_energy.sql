WITH sources AS (
    SELECT ordinal - 1 AS source, config->'primary' AS primary_point, config->'backup' AS backup_point
    FROM jsonb_array_elements($1::jsonb) WITH ORDINALITY AS s(config, ordinal)
), points AS (
    SELECT s.source, k.backup, k.point->>'redis_key' AS redis_key, k.point->>'point_id' AS point_id,
           (k.point->>'factor')::float8 AS factor, (k.point->>'daily')::bool AS daily
    FROM sources s CROSS JOIN LATERAL
        (VALUES (false, primary_point), (true, backup_point)) AS k(backup, point)
    WHERE k.point IS DISTINCT FROM 'null'::jsonb
), buckets AS (
    SELECT ordinal - 1 AS bucket, (bounds->>'start')::timestamptz AS start_at,
           (bounds->>'end')::timestamptz AS end_at
    FROM jsonb_array_elements($2::jsonb) WITH ORDINALITY AS b(bounds, ordinal)
), bounds AS (
    SELECT MIN(start_at) AS start_at, MAX(end_at) AS end_at FROM buckets
), slices AS (
    SELECT b.bucket, d.local_day::date AS local_day,
           GREATEST(b.start_at, d.local_day AT TIME ZONE $3::text) AS start_at,
           LEAST(b.end_at, (d.local_day + INTERVAL '1 day') AT TIME ZONE $3::text) AS end_at
    FROM buckets b CROSS JOIN LATERAL generate_series(
        date_trunc('day', b.start_at AT TIME ZONE $3::text),
        date_trunc('day', (b.end_at - INTERVAL '1 microsecond') AT TIME ZONE $3::text),
        INTERVAL '1 day'
    ) AS d(local_day)
), readings AS (
    SELECT DISTINCT ON (p.source, p.backup, COALESCE(h.source_time, h.time)) p.*, COALESCE(h.source_time, h.time) AS time,
           CASE WHEN h.value >= 0 AND h.value < 'Infinity'::float8 THEN h.value END AS value,
           (COALESCE(h.source_time, h.time) AT TIME ZONE $3::text)::date AS local_day
    FROM points p JOIN history h USING (redis_key, point_id) CROSS JOIN bounds b
    WHERE h.time >= b.start_at - INTERVAL '5 minutes'
      AND h.time <= LEAST(b.end_at + INTERVAL '5 minutes', $4::timestamptz) + INTERVAL '5 minutes'
      AND COALESCE(h.source_time, h.time) >= b.start_at - INTERVAL '5 minutes'
      AND COALESCE(h.source_time, h.time) <= LEAST(b.end_at + INTERVAL '5 minutes', $4::timestamptz)
    ORDER BY p.source, p.backup, COALESCE(h.source_time, h.time), h.time DESC, h.value DESC NULLS LAST
), samples AS (
    SELECT r.*, LAG(time) OVER series AS before_at, LAG(value) OVER series AS before_value,
           LAG(local_day) OVER series AS before_day, LEAD(time) OVER series AS next_at,
           local_day::timestamp AT TIME ZONE $3::text AS midnight
    FROM readings r WINDOW series AS (PARTITION BY source, backup ORDER BY time)
), segments AS (
    SELECT s.source, s.backup, piece.start_at, piece.end_at, piece.increment * s.factor AS increment,
           piece.local_day, piece.first_seen, piece.last_seen
    FROM samples s CROSS JOIN bounds b CROSS JOIN LATERAL (
        -- A normal increase. Split at the local date boundary for daily source selection.
        SELECT s.before_at AS start_at, s.time AS end_at, s.value - s.before_value AS increment,
               s.local_day, s.before_at AS first_seen, s.time AS last_seen
        WHERE s.value >= s.before_value AND s.before_day = s.local_day
        UNION ALL
        SELECT s.before_at, s.midnight, CASE WHEN s.value >= s.before_value
            THEN (s.value - s.before_value) * EXTRACT(EPOCH FROM s.midnight - s.before_at)
                / NULLIF(EXTRACT(EPOCH FROM s.time - s.before_at), 0)
            ELSE 0 END, s.before_day, s.before_at, s.time
        WHERE s.before_day < s.local_day AND (s.value >= s.before_value OR s.daily)
        UNION ALL
        SELECT s.midnight, s.time, CASE WHEN s.value >= s.before_value
            THEN (s.value - s.before_value) * EXTRACT(EPOCH FROM s.time - s.midnight)
                / NULLIF(EXTRACT(EPOCH FROM s.time - s.before_at), 0)
            ELSE s.value END, s.local_day, s.before_at, s.time
        WHERE s.before_day < s.local_day AND (s.value >= s.before_value OR s.daily)
        UNION ALL
        -- The trailing boundary may use the last observation within the
        -- same five-minute tolerance as the endpoint used by counter_query.
        SELECT s.time, b.end_at, 0, s.local_day, s.time, s.time
        WHERE s.next_at IS NULL AND s.value IS NOT NULL AND s.time > b.start_at
            AND s.local_day = ((b.end_at - INTERVAL '1 microsecond') AT TIME ZONE $3::text)::date
            AND b.end_at - s.time <= INTERVAL '5 minutes'
    ) AS piece
    WHERE piece.end_at > piece.start_at AND piece.increment IS NOT NULL
      AND ((s.before_value IS NOT NULL AND s.time - s.before_at <= INTERVAL '5 minutes')
           OR (piece.first_seen = s.time AND piece.last_seen = s.time))
), observed AS (
    SELECT b.bucket, b.local_day, s.source, s.backup,
           SUM(EXTRACT(EPOCH FROM LEAST(s.end_at, b.end_at) - GREATEST(s.start_at, b.start_at)))::float8 AS covered,
           SUM(s.increment * EXTRACT(EPOCH FROM LEAST(s.end_at, b.end_at) - GREATEST(s.start_at, b.start_at))
                       / EXTRACT(EPOCH FROM s.end_at - s.start_at))::float8 AS recorded,
           MIN(s.first_seen) AS first_seen, MAX(s.last_seen) AS last_seen
    FROM slices b JOIN segments s ON s.local_day = b.local_day
      AND s.start_at < b.end_at AND b.start_at < s.end_at
    GROUP BY b.bucket, b.local_day, s.source, s.backup
), expected_days AS (
    SELECT local_day, SUM(EXTRACT(EPOCH FROM end_at - start_at))::float8 AS seconds
    FROM slices GROUP BY local_day
), daily_choice AS (
    SELECT o.local_day, o.source,
           COALESCE(SUM(covered) FILTER (WHERE backup), 0) + 0.000001 >= d.seconds
           AND COALESCE(SUM(covered) FILTER (WHERE NOT backup), 0) + 0.000001 < d.seconds AS backup
    FROM observed o JOIN expected_days d USING (local_day)
    GROUP BY o.local_day, o.source, d.seconds
), totals AS (
    SELECT bucket, source, SUM(covered) AS covered, SUM(recorded) AS recorded,
           BOOL_OR(backup) AS used_backup, BOOL_OR(NOT backup) AS used_primary,
           MIN(first_seen) AS first_seen, MAX(last_seen) AS last_seen
    FROM observed JOIN daily_choice USING (local_day, source, backup)
    GROUP BY bucket, source
)
SELECT jsonb_build_object(
    'bucket', b.bucket, 'source', s.source,
    'value', CASE WHEN t.covered + 0.000001 >= EXTRACT(EPOCH FROM b.end_at - b.start_at) THEN t.recorded END,
    'recorded_value', t.recorded, 'covered_seconds', COALESCE(t.covered, 0),
    'used_backup', COALESCE(t.used_backup, false), 'used_primary', COALESCE(t.used_primary, false),
    'first_seen', t.first_seen, 'last_seen', t.last_seen
) AS energy
FROM buckets b CROSS JOIN sources s LEFT JOIN totals t USING (bucket, source)
ORDER BY s.source, b.bucket
