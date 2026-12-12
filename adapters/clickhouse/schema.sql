
--
-- Database schema
--

CREATE DATABASE IF NOT EXISTS default;

CREATE TABLE default.schema_migrations
(
    `version` String,
    `ts` DateTime DEFAULT now(),
    `applied` UInt8 DEFAULT 1
)
ENGINE = ReplacingMergeTree(ts)
PRIMARY KEY version
ORDER BY version
SETTINGS index_granularity = 8192;

CREATE TABLE default.stol_events
(
    `specversion` LowCardinality(String),
    `id` String,
    `source` LowCardinality(String),
    `type` LowCardinality(String),
    `time` DateTime64(3, 'UTC'),
    `subject` String,
    `data` JSON(command Nullable(String), duration_ms Nullable(UInt64), exit Nullable(Int32), `from` Nullable(String), message Nullable(String), reason LowCardinality(Nullable(String)), stderr Nullable(String), to Nullable(String)),
    `received` DateTime64(3, 'UTC') DEFAULT now64(3)
)
ENGINE = MergeTree
ORDER BY (source, subject, time)
SETTINGS index_granularity = 8192;

CREATE TABLE default.stol_users_in_use
(
    `role` LowCardinality(String),
    `user` String,
    `since` DateTime64(3, 'UTC') DEFAULT now64(3)
)
ENGINE = MergeTree
ORDER BY (role, since)
SETTINGS index_granularity = 8192;


--
-- Dbmate schema migrations
--

INSERT INTO default.schema_migrations (version) VALUES
    ('20261210000000'),
    ('20261211000000');
