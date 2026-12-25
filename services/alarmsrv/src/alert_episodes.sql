, inventory AS (__inventory_query__),
records AS (
    SELECT id, rule_id, service_type, channel_id, data_type, point_id, warning_level,
           device_name, triggered_at, recovered_at, rule_snapshot, 0 AS active
    FROM alert_event WHERE triggered_at >= (SELECT start_at FROM time_bounds) AND triggered_at < (SELECT end_at FROM time_bounds)
    UNION ALL
    SELECT id, rule_id, service_type, channel_id, data_type, point_id, warning_level,
           device_name, triggered_at, NULL, rule_snapshot, 1
    FROM alert WHERE status = 'active' AND triggered_at >= (SELECT start_at FROM time_bounds) AND triggered_at < (SELECT end_at FROM time_bounds)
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
)
