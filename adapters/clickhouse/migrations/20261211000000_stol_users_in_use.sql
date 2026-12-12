-- Which user of each pair is in use: the second migration.
--
-- Each role, `writer` and `reader`, has two users, `stol_<role>_a` and
-- `stol_<role>_b` (adapters/clickhouse/setup, `users`). A new password is
-- given to the one not in use, which then is the one in use, so a host
-- still holding the other keeps working until it is handed the new one.
-- One row is one such change; the newest row of a role says which of its
-- two is in use. Only `setup credentials` writes it, as `default`; the
-- writers and readers are granted nothing on it. It holds names, never a
-- password.
--
-- A migration that is on main is never changed: what comes next is a new file.


-- migrate:up
CREATE TABLE IF NOT EXISTS stol_users_in_use
(
    role  LowCardinality(String),           -- writer, reader
    user  String,                           -- stol_writer_a, ...
    since DateTime64(3, 'UTC') DEFAULT now64(3)
)
ENGINE = MergeTree
ORDER BY (role, since);

-- migrate:down
DROP TABLE IF EXISTS stol_users_in_use;
