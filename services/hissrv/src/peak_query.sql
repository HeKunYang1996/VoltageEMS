WITH requested AS (
    SELECT DISTINCT redis_key, point_id
    FROM UNNEST($3::TEXT[], $4::TEXT[]) AS s(redis_key, point_id)
), samples AS (
    SELECT h.redis_key, h.point_id, h.time, h.value,
           FLOOR(EXTRACT(EPOCH FROM (h.time - $1::timestamptz)) / $5::bigint)::bigint AS bucket,
           MIN(h.value) OVER series AS minimum,
           MAX(h.value) OVER series AS maximum,
           LEAD(h.time) OVER (series ORDER BY h.time, h.value) AS next_time
    FROM history h
    JOIN requested r USING (redis_key, point_id)
    WHERE h.time >= $1::timestamptz AND h.time < $2::timestamptz
      AND h.value > '-Infinity'::double precision AND h.value < 'Infinity'::double precision
    WINDOW series AS (PARTITION BY h.redis_key, h.point_id)
), peaks AS (
    SELECT DISTINCT ON (redis_key, point_id, bucket)
           redis_key, point_id, bucket, value, time
    FROM samples
    ORDER BY redis_key, point_id, bucket,
        CASE WHEN $7::text = 'max' THEN value END DESC,
        CASE WHEN $7::text = 'min' THEN value END ASC,
        CASE WHEN $7::text = 'last' THEN time END DESC,
        time, value DESC
), weighted AS (
    SELECT *, CASE WHEN next_time IS NOT NULL
                   THEN LEAST(EXTRACT(EPOCH FROM next_time - time), 3600) END AS weight
    FROM samples
), summaries AS (
    SELECT redis_key, point_id, jsonb_build_object(
        'minimum', MIN(value),
        'minimum_time', MIN(time) FILTER (WHERE value = minimum),
        'maximum', MAX(value),
        'maximum_time', MIN(time) FILTER (WHERE value = maximum),
        'average', COALESCE(SUM(value * weight) / NULLIF(SUM(weight), 0), MIN(value)),
        'sample_average', AVG(value)
    ) AS summary
    FROM weighted
    GROUP BY redis_key, point_id
), held AS (
    SELECT redis_key, point_id, value, time,
           LEAST(LEAD(time) OVER (PARTITION BY redis_key, point_id ORDER BY time, value DESC),
                 time + INTERVAL '5 minutes', $2::timestamptz) AS until_at
    FROM history
    JOIN requested USING (redis_key, point_id)
    WHERE $7::text = 'time_weighted_mean'
      AND time >= $1::timestamptz - INTERVAL '5 minutes' AND time < $2::timestamptz
), weighted_buckets AS (
    SELECT h.redis_key, h.point_id, n AS bucket, SUM(h.value * w.seconds) / NULLIF(SUM(w.seconds), 0) AS value
    FROM held h
    CROSS JOIN LATERAL generate_series(
        GREATEST(0, FLOOR(EXTRACT(EPOCH FROM h.time - $1::timestamptz) / $5::bigint)::bigint),
        LEAST($6::bigint - 1, FLOOR(EXTRACT(EPOCH FROM h.until_at - $1::timestamptz) / $5::bigint)::bigint)
    ) AS part(n)
    CROSS JOIN LATERAL (SELECT EXTRACT(EPOCH FROM
        LEAST(h.until_at, $1::timestamptz + (n + 1) * $5::bigint * INTERVAL '1 second')
        - GREATEST(h.time, $1::timestamptz + n * $5::bigint * INTERVAL '1 second'))::float8 AS seconds
    ) w
    WHERE h.value > '-Infinity'::float8 AND h.value < 'Infinity'::float8 AND w.seconds > 0
    GROUP BY h.redis_key, h.point_id, n
)

SELECT $1::timestamptz + (b.bucket * $5::bigint) * INTERVAL '1 second' AS time,
       r.redis_key, r.point_id,
       CASE WHEN $7::text = 'time_weighted_mean' THEN w.value ELSE p.value END AS value,
       CASE WHEN $7::text <> 'time_weighted_mean' THEN p.time END AS observed_at, false AS truncated,
       CASE WHEN b.bucket = 0 THEN s.summary END AS summary
FROM requested r
CROSS JOIN generate_series(0::bigint, $6::bigint - 1) AS b(bucket)
LEFT JOIN peaks p USING (redis_key, point_id, bucket)
LEFT JOIN weighted_buckets w USING (redis_key, point_id, bucket)
LEFT JOIN summaries s ON s.redis_key = r.redis_key AND s.point_id = r.point_id
ORDER BY r.redis_key, r.point_id, time
