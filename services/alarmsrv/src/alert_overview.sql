WITH records AS (
    SELECT id, rule_id, service_type, channel_id, data_type, point_id, warning_level,
           device_name, triggered_at, recovered_at, 0 AS active
    FROM alert_event WHERE triggered_at >= ?1 AND triggered_at < ?2
    UNION ALL
    SELECT id, rule_id, service_type, channel_id, data_type, point_id, warning_level,
           device_name, triggered_at, NULL, 1
    FROM alert WHERE status = 'active' AND triggered_at >= ?1 AND triggered_at < ?2
), ranked AS (
    SELECT *, ROW_NUMBER() OVER (
        PARTITION BY service_type, channel_id, rule_id, data_type, point_id, triggered_at
        ORDER BY recovered_at DESC, active DESC, id DESC
    ) AS episode_row
    FROM records
), episodes AS (
    SELECT *, CASE WHEN service_type = 'inst' AND channel_id > 0 THEN channel_id END AS instance_id
    FROM ranked WHERE episode_row = 1
), devices AS (
    SELECT instance_id, COUNT(*) AS total, COUNT(*) FILTER (WHERE warning_level = 1) AS critical
    FROM episodes WHERE instance_id IS NOT NULL
    GROUP BY instance_id
    ORDER BY total DESC, critical DESC, instance_id
    LIMIT 5
)
SELECT NULL AS instance_id, NULL AS name, warning_level AS level, COUNT(*) AS total,
       COUNT(*) FILTER (WHERE instance_id IS NULL) AS extra
FROM episodes GROUP BY warning_level
UNION ALL
SELECT d.instance_id,
       (SELECT NULLIF(e.device_name, '') FROM episodes e
        WHERE e.instance_id = d.instance_id AND NULLIF(e.device_name, '') IS NOT NULL
        ORDER BY e.triggered_at DESC, e.id DESC LIMIT 1),
       NULL, d.total, d.critical
FROM devices d
ORDER BY total DESC, extra DESC, instance_id ASC
