WITH requested AS (
    SELECT DISTINCT redis_key, point_id
    FROM UNNEST($3::TEXT[], $4::TEXT[]) AS s(redis_key, point_id)
), buckets AS (
    SELECT n AS bucket, $1::timestamptz + n * $5::bigint * INTERVAL '1 second' AS begin_at,
           CASE WHEN n = $6::bigint - 1 THEN $2::timestamptz
                ELSE $1::timestamptz + (n + 1) * $5::bigint * INTERVAL '1 second' END AS end_at
    FROM generate_series(0::bigint, $6::bigint - 1) n
), readings AS (
    SELECT DISTINCT ON (h.redis_key, h.point_id, h.time) h.redis_key, h.point_id, h.time,
           CASE WHEN h.value > '-Infinity'::float8 AND h.value < 'Infinity'::float8
                     AND (NOT $7::bool OR h.value BETWEEN 0 AND 100)
                THEN h.value END AS value
    FROM history h JOIN requested r USING (redis_key, point_id)
    WHERE h.time >= $1::timestamptz - INTERVAL '5 minutes'
      AND h.time <= $2::timestamptz + INTERVAL '5 minutes'
    ORDER BY h.redis_key, h.point_id, h.time, h.value DESC
), samples AS (
    SELECT *, FLOOR(EXTRACT(EPOCH FROM (time - $1::timestamptz)) / $5::bigint)::bigint AS bucket,
           LEAD(time) OVER series AS next_time, LEAD(value) OVER series AS next_value
    FROM readings
    WINDOW series AS (PARTITION BY redis_key, point_id ORDER BY time)
), levels AS (
    SELECT *, MIN(value) OVER bucket_series AS minimum, MAX(value) OVER bucket_series AS maximum
    FROM samples
    WHERE time >= $1::timestamptz AND time < $2::timestamptz AND value IS NOT NULL
    WINDOW bucket_series AS (PARTITION BY redis_key, point_id, bucket)
), extrema AS (
    SELECT redis_key, point_id, bucket, MIN(minimum) AS minimum, MAX(maximum) AS maximum,
           MIN(time) FILTER (WHERE value = minimum) AS minimum_time,
           MIN(time) FILTER (WHERE value = maximum) AS maximum_time,
           MIN(time) AS first_at, MAX(time) AS last_at
    FROM levels GROUP BY redis_key, point_id, bucket
), weights AS (
    SELECT s.redis_key, s.point_id, b.bucket, s.value,
           EXTRACT(EPOCH FROM LEAST(s.next_time, b.end_at) - GREATEST(s.time, b.begin_at)) AS seconds
    FROM samples s
    CROSS JOIN LATERAL generate_series(GREATEST(s.bucket, 0), LEAST(
        FLOOR(EXTRACT(EPOCH FROM (s.next_time - $1::timestamptz)) / $5::bigint)::bigint, $6::bigint - 1
    )) AS idx(n)
    JOIN buckets b ON b.bucket = idx.n AND s.time < b.end_at AND s.next_time > b.begin_at
    WHERE s.value IS NOT NULL AND s.next_value IS NOT NULL
      AND s.next_time - s.time <= INTERVAL '5 minutes'
), integrals AS (
    SELECT redis_key, point_id, bucket, SUM(seconds) AS covered,
           SUM(GREATEST(value, 0) * seconds) / 3600 AS positive,
           SUM(GREATEST(-value, 0) * seconds) / 3600 AS negative
    FROM weights GROUP BY redis_key, point_id, bucket
)
SELECT b.begin_at AS time, r.redis_key, r.point_id, NULL::float8 AS value,
       e.last_at AS observed_at, e.first_at AS first_sample_at, false AS truncated, NULL::jsonb AS summary,
       CASE WHEN e.last_at IS NOT NULL OR i.covered IS NOT NULL THEN jsonb_build_object(
           'minimum', e.minimum, 'minimum_time', e.minimum_time,
           'maximum', e.maximum, 'maximum_time', e.maximum_time,
           'covered_seconds', COALESCE(i.covered, 0),
           'positive_hours', COALESCE(i.positive, 0),
           'negative_hours', COALESCE(i.negative, 0)
       ) END AS profile
FROM requested r CROSS JOIN buckets b
LEFT JOIN extrema e ON e.redis_key = r.redis_key AND e.point_id = r.point_id AND e.bucket = b.bucket
LEFT JOIN integrals i ON i.redis_key = r.redis_key AND i.point_id = r.point_id AND i.bucket = b.bucket
ORDER BY r.redis_key, r.point_id, b.begin_at
