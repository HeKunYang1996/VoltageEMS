WITH requested AS (
    SELECT DISTINCT redis_key, point_id
    FROM UNNEST($3::TEXT[], $4::TEXT[]) AS s(redis_key, point_id)
), buckets AS (
    SELECT $1::timestamptz + (n * $5::bigint) * INTERVAL '1 second' AS start_time,
           CASE WHEN n = $6::bigint - 1 THEN $2::timestamptz
                ELSE $1::timestamptz + ((n + 1) * $5::bigint) * INTERVAL '1 second' END AS end_time
    FROM generate_series(0::bigint, $6::bigint - 1) AS n
)
SELECT b.start_time AS time, r.redis_key, r.point_id,
       CASE WHEN a.valid AND a.drops = 0 THEN last_sample.value - first_sample.value END AS value,
       last_sample.time AS observed_at, first_sample.time AS first_sample_at,
       false AS truncated, NULL::jsonb AS summary,
       CASE WHEN a.valid AND a.drops = 1 THEN jsonb_build_object(
           'time', a.reset_time, 'value', last_sample.value,
           'increase_before', a.increase_before
       ) END AS counter_reset
FROM requested r CROSS JOIN buckets b
LEFT JOIN LATERAL (
    SELECT h.value, h.time
    FROM history h
    WHERE h.redis_key = r.redis_key AND h.point_id = r.point_id
      AND h.time <= b.start_time AND h.time >= b.start_time - INTERVAL '5 minutes'
    ORDER BY h.time DESC, h.value DESC
    LIMIT 1
) first_sample ON true
LEFT JOIN LATERAL (
    SELECT h.value, h.time
    FROM history h
    WHERE h.redis_key = r.redis_key AND h.point_id = r.point_id
      AND h.time > b.start_time AND h.time <= b.end_time
      AND h.time >= b.end_time - INTERVAL '5 minutes'
    ORDER BY h.time DESC, h.value DESC
    LIMIT 1
) last_sample ON true
LEFT JOIN LATERAL (
    SELECT BOOL_AND(value IS NOT NULL AND value >= 0 AND value < 'Infinity'::float8) AS valid,
           COUNT(*) FILTER (WHERE value < previous) AS drops,
           MIN(time) FILTER (WHERE value < previous) AS reset_time,
           MIN(previous - first_sample.value) FILTER (
               WHERE value < previous AND time - previous_time <= INTERVAL '5 minutes'
           ) AS increase_before
    FROM (
        SELECT h.value, h.time,
               LAG(h.value, 1, first_sample.value) OVER samples AS previous,
               LAG(h.time, 1, first_sample.time) OVER samples AS previous_time
        FROM history h
        WHERE h.redis_key = r.redis_key AND h.point_id = r.point_id
          AND h.time > b.start_time AND h.time <= b.end_time
        WINDOW samples AS (ORDER BY h.time, h.value DESC)
    ) samples
    WHERE first_sample.value >= 0 AND first_sample.value < 'Infinity'::float8
      AND last_sample.value >= 0 AND last_sample.value < 'Infinity'::float8
) a ON true
ORDER BY r.redis_key, r.point_id, b.start_time
