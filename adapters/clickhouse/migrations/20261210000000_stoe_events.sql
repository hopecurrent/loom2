-- The table stoe's events are posted into: the first migration.
--
-- One row is one event: a CloudEvent, version 1.0, as JSON (decision 0025,
-- "Read without asking"). The event is inserted as it is, with
-- `FORMAT JSONEachRow` (adapters/README.md says the URL). Each top-level
-- attribute lands in the column of its name. `data` lands in one column of
-- the JSON type, whose eight fields are declared with their types: each is
-- stored as its own column, read as `data.exit`, `data.reason`, and so on.
-- A field not declared here is kept too, as a dynamic path, so an event
-- that grows a field loses nothing. A field an event does not carry is
-- NULL.
--
-- Needs ClickHouse 25.3 or later, where the JSON type is production ready.
-- ClickHouse Cloud is. dbmate applies it (adapters/README.md, "The table").
-- A migration that is on main is never changed: what comes next is a new file.


-- migrate:up
CREATE TABLE IF NOT EXISTS stoe_events
(
    -- The CloudEvents attributes stoe sends.
    specversion LowCardinality(String),
    id          String,                     -- unique within its source
    source      LowCardinality(String),     -- the weave's name
    type        LowCardinality(String),     -- stoelzl.record.posted, ...
    time        DateTime64(3, 'UTC'),       -- RFC 3339, read best effort
    subject     String,                     -- the record's ID

    -- What applies of the eight, by the event's type.
    data JSON
    (
        `from`      Nullable(String),       -- a state
        `to`        Nullable(String),       -- a state
        reason      LowCardinality(Nullable(String)),  -- Posted, Refused, ...
        message     Nullable(String),
        command     Nullable(String),
        exit        Nullable(Int32),
        stderr      Nullable(String),       -- its end, at most log_keep
        duration_ms Nullable(UInt64)
    ),

    -- When the row arrived, not when the event happened.
    received    DateTime64(3, 'UTC') DEFAULT now64(3)
)
ENGINE = MergeTree
ORDER BY (source, subject, time);

-- migrate:down
DROP TABLE IF EXISTS stoe_events;
