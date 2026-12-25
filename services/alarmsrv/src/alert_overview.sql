 devices AS (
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
