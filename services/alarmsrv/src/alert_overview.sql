WITH inventory AS (__inventory_query__),
records AS (
    SELECT id, rule_id, service_type, channel_id, data_type, point_id, warning_level,
           device_name, triggered_at, recovered_at, rule_snapshot, 0 AS active
    FROM alert_event WHERE triggered_at >= ?1 AND triggered_at < ?2
    UNION ALL
    SELECT id, rule_id, service_type, channel_id, data_type, point_id, warning_level,
           device_name, triggered_at, NULL, rule_snapshot, 1
    FROM alert WHERE status = 'active' AND triggered_at >= ?1 AND triggered_at < ?2
), lifetimes AS (
    SELECT r.*, i.created_at AS current_version,
           CASE WHEN r.service_type = 'inst' AND r.channel_id > 0 THEN r.channel_id END AS instance_id,
           COALESCE(
               CASE WHEN json_valid(r.rule_snapshot) THEN json_extract(r.rule_snapshot, '$.instance_created_at') END,
               CASE WHEN unixepoch(i.created_at) <= r.triggered_at THEN i.created_at END,
               'legacy'
           ) AS device_version
    FROM records r LEFT JOIN inventory i ON r.service_type = 'inst' AND i.instance_id = r.channel_id
), ranked AS (
    SELECT *, ROW_NUMBER() OVER (
        PARTITION BY service_type, channel_id, device_version, rule_id, data_type, point_id, triggered_at
        ORDER BY recovered_at DESC, active DESC, id DESC
    ) AS episode_row
    FROM lifetimes
), episodes AS (
    SELECT * FROM ranked WHERE episode_row = 1
), devices AS (
    SELECT instance_id, device_version, current_version,
           COUNT(*) AS total, COUNT(*) FILTER (WHERE warning_level = 1) AS critical
    FROM episodes WHERE instance_id IS NOT NULL
    GROUP BY instance_id, device_version, current_version
    ORDER BY total DESC, critical DESC, instance_id, device_version
    LIMIT 5
)
SELECT NULL AS instance_id, NULL AS name, warning_level AS level, COUNT(*) AS total,
       COUNT(*) FILTER (WHERE instance_id IS NULL) AS extra, NULL AS is_deleted, NULL AS device_version
FROM episodes GROUP BY warning_level
UNION ALL
SELECT d.instance_id,
       (SELECT NULLIF(e.device_name, '') FROM episodes e
        WHERE e.instance_id = d.instance_id AND e.device_version = d.device_version
          AND NULLIF(e.device_name, '') IS NOT NULL
        ORDER BY e.triggered_at DESC, e.id DESC LIMIT 1),
       NULL, d.total, d.critical,
       CASE WHEN ?3 THEN d.current_version IS NULL OR d.device_version <> d.current_version END,
       d.device_version
FROM devices d
ORDER BY total DESC, extra DESC, instance_id ASC, device_version ASC
